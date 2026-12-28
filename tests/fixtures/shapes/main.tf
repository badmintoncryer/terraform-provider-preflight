provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  allowed_account_ids         = ["123456789012"]
  skip_metadata_api_check     = true
}
# Resources whose rules need several of them together, or their arguments in another shape. bad breaks a rule, good is the same without the fault

# Records of one name are checked together
resource "aws_route53_zone" "z" {
  name = "example.com"
}
resource "aws_route53_record" "bad_simple" {
  zone_id = aws_route53_zone.z.id
  name    = "bad.example.com"
  type    = "A"
  ttl     = 60
  records = ["192.0.2.1"]
}
resource "aws_route53_record" "bad_weighted" {
  zone_id        = aws_route53_zone.z.id
  name           = "bad.example.com"
  type           = "A"
  ttl            = 60
  records        = ["192.0.2.2"]
  set_identifier = "a"
  weighted_routing_policy {
    weight = 10
  }
}
resource "aws_route53_record" "good" {
  count          = 2
  zone_id        = aws_route53_zone.z.id
  name           = "good.example.com"
  type           = "A"
  ttl            = 60
  records        = ["192.0.2.${count.index}"]
  set_identifier = "w${count.index}"
  weighted_routing_policy {
    weight = 10
  }
}
# The key has to be there first. A reference to it is enough
resource "aws_kms_key" "k" {
  key_usage                = "SIGN_VERIFY"
  customer_master_key_spec = "ECC_NIST_P256"
}
resource "aws_kms_key_policy" "k" {
  key_id = aws_kms_key.k.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Principal = { AWS = "arn:aws:iam::123456789012:root" }, Action = "kms:*", Resource = "*" },
      { Effect = "Allow", Principal = { Service = "dnssec-route53.amazonaws.com" }, Action = ["kms:DescribeKey", "kms:GetPublicKey", "kms:Sign", "kms:CreateGrant"], Resource = "*" },
    ]
  })
}
resource "aws_route53_key_signing_key" "k" {
  hosted_zone_id             = aws_route53_zone.z.id
  key_management_service_arn = aws_kms_key.k.arn
  name                       = "ksk"
}
resource "aws_route53_hosted_zone_dnssec" "bad" {
  hosted_zone_id = aws_route53_zone.z.id
}
resource "aws_route53_zone" "signed" {
  name = "example.org"
}
resource "aws_route53_key_signing_key" "signed" {
  hosted_zone_id             = aws_route53_zone.signed.id
  key_management_service_arn = aws_kms_key.k.arn
  name                       = "ksk"
}
resource "aws_route53_hosted_zone_dnssec" "good" {
  hosted_zone_id = aws_route53_key_signing_key.signed.hosted_zone_id
}

# Notifications are lists by kind of target
resource "aws_s3_bucket" "b" {
  bucket = "example-notifications"
}
resource "aws_sqs_queue" "fifo" {
  name       = "events.fifo"
  fifo_queue = true
}
resource "aws_sqs_queue_policy" "fifo" {
  queue_url = aws_sqs_queue.fifo.id
  policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Principal = { Service = "s3.amazonaws.com" }, Action = "sqs:SendMessage", Resource = aws_sqs_queue.fifo.arn }]
  })
}
resource "aws_s3_bucket_notification" "bad" {
  bucket = aws_s3_bucket.b.id
  queue {
    queue_arn = aws_sqs_queue.fifo.arn
    events    = ["s3:ObjectCreated:*"]
  }
}
resource "aws_s3_bucket" "g" {
  bucket = "example-notifications-good"
}
resource "aws_s3_bucket_notification" "good" {
  bucket = aws_s3_bucket.g.id
  lambda_function {
    lambda_function_arn = "arn:aws:lambda:us-east-1:123456789012:function:f"
    events              = ["s3:ObjectCreated:*"]
    filter_prefix       = "a/"
  }
  lambda_function {
    lambda_function_arn = "arn:aws:lambda:us-east-1:123456789012:function:f"
    events              = ["s3:ObjectCreated:*"]
    filter_prefix       = "b/"
  }
}

# Statements of a web ACL are blocks within blocks
resource "aws_wafv2_web_acl" "bad" {
  name  = "bad"
  scope = "REGIONAL"
  default_action {
    allow {}
  }
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "bad"
    sampled_requests_enabled   = false
  }
  rule {
    name     = "managed"
    priority = 1
    override_action {
      none {}
    }
    statement {
      managed_rule_group_statement {
        vendor_name = "AWS"
        name        = "AWSManagedRulesNoSuchRuleSet"
      }
    }
    visibility_config {
      cloudwatch_metrics_enabled = false
      metric_name                = "managed"
      sampled_requests_enabled   = false
    }
  }
}
resource "aws_wafv2_web_acl" "good" {
  name  = "good"
  scope = "REGIONAL"
  default_action {
    allow {}
  }
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "good"
    sampled_requests_enabled   = false
  }
  rule {
    name     = "nested"
    priority = 1
    action {
      block {}
    }
    statement {
      and_statement {
        statement {
          geo_match_statement {
            country_codes = ["JP"]
          }
        }
        statement {
          not_statement {
            statement {
              label_match_statement {
                scope = "LABEL"
                key   = "a"
              }
            }
          }
        }
      }
    }
    visibility_config {
      cloudwatch_metrics_enabled = false
      metric_name                = "nested"
      sampled_requests_enabled   = false
    }
  }
}

resource "aws_wafv2_rule_group" "good" {
  name     = "good"
  scope    = "REGIONAL"
  capacity = 1
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "good"
    sampled_requests_enabled   = false
  }
  rule {
    name     = "empty-block"
    priority = 1
    action {
      block {}
    }
    statement {
      geo_match_statement {
        country_codes = ["JP"]
      }
    }
    visibility_config {
      cloudwatch_metrics_enabled = false
      metric_name                = "empty-block"
      sampled_requests_enabled   = false
    }
  }
}

# A plan does not show a write-only argument
resource "aws_bedrockagentcore_oauth2_credential_provider" "good" {
  name                       = "good"
  credential_provider_vendor = "CustomOauth2"
  oauth2_provider_config {
    custom_oauth2_provider_config {
      client_id_wo                  = "id"
      client_secret_wo              = "secret"
      client_credentials_wo_version = 1
      oauth_discovery {
        discovery_url = "https://example.com/.well-known/openid-configuration"
      }
    }
  }
}

<<<<<<< HEAD
=======
# Neither does it show that one is null
variable "password" {
  type    = string
  default = null
}
resource "aws_redshift_cluster" "good" {
  cluster_identifier         = "good"
  node_type                  = "ra3.large"
  master_username            = "admin"
  manage_master_password     = true
  master_password_wo         = var.password
  master_password_wo_version = var.password == null ? null : 1
  skip_final_snapshot        = true
}

>>>>>>> origin/names
# The account of the deployment is the one that the provider allows
resource "aws_cloudwatch_metric_stream" "bad" {
  name          = "bad"
  role_arn      = "arn:aws:iam::210987654321:role/r"
  firehose_arn  = "arn:aws:firehose:us-east-1:123456789012:deliverystream/d"
  output_format = "json"
}
resource "aws_cloudwatch_metric_stream" "good" {
  name          = "good"
  role_arn      = "arn:aws:iam::123456789012:role/r"
  firehose_arn  = "arn:aws:firehose:us-east-1:123456789012:deliverystream/d"
  output_format = "json"
}

# A policy of a role is a resource of its own. The two of bad are too long together
locals {
  long = { for n, k in { bad_a = 60, bad_b = 60, good_a = 60, good_b = 10 } : n => jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "s3:GetObject", Resource = [for i in range(k) : "arn:aws:s3:::a-bucket-with-a-long-name-${n}-${i}/with/a/long/prefix/that/fills/the/policy/*"] }]
  }) }
}
resource "aws_iam_role" "r" {
  for_each = toset(["bad", "good"])
  name     = each.key
  assume_role_policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = "lambda.amazonaws.com" } }]
  })
}
resource "aws_iam_role_policy" "p" {
  for_each = local.long
  name     = each.key
  role     = aws_iam_role.r[split("_", each.key)[0]].name
  policy   = each.value
}

# So are those of a user
resource "aws_iam_user" "u" {
  name = "u"
}
resource "aws_iam_user_policy" "bad" {
  count = 2
  name  = "p${count.index}"
  user  = aws_iam_user.u.name
  policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "s3:GetObject", Resource = [for i in range(16) : "arn:aws:s3:::a-bucket-with-a-long-name-${count.index}-${i}/with/a/long/prefix/that/fills/the/policy/*"] }]
  })
}

# The usual statement against requests without TLS does not lock anybody out
resource "aws_efs_file_system" "f" {
}
resource "aws_efs_file_system_policy" "good" {
  file_system_id = aws_efs_file_system.f.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Deny", Principal = { AWS = "*" }, Action = "*", Condition = { Bool = { "aws:SecureTransport" = "false" } } },
      { Effect = "Allow", Principal = { AWS = "*" }, Action = "elasticfilesystem:ClientMount" },
    ]
  })
}
