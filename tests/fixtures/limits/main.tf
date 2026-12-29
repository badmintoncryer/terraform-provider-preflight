# The first eight break a limit of the AWS API that no rule is about. AWS turned down all eight (2026-12-29), and took the same settings
# within the limit
terraform {
  required_providers { aws = { source = "hashicorp/aws", version = ">= 6.0" } }
}
provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
locals {
  long  = replace(format("%1000s", ""), " ", "a")
  trust = jsonencode({ Version = "2012-10-17", Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = ["lexv2.amazonaws.com", "scheduler.amazonaws.com"] } }] })
}
resource "aws_iam_role" "pattern" {
  name               = "example"
  description        = "Role for the app — read only"
  assume_role_policy = local.trust
}
resource "aws_iam_policy" "length" {
  name        = "example"
  description = "${local.long}a"
  policy      = jsonencode({ Version = "2012-10-17", Statement = [{ Effect = "Allow", Action = "s3:ListAllMyBuckets", Resource = "*" }] })
}
resource "aws_lambda_function" "handler" {
  function_name = "example"
  role          = aws_iam_role.pattern.arn
  handler       = "index .handler"
  runtime       = "nodejs22.x"
  s3_bucket     = "example"
  s3_key        = "example.zip"
}
resource "aws_ssm_parameter" "placeholder" {
  name   = "/example"
  type   = "SecureString"
  value  = "x"
  key_id = "<YOUR KMS KEY ARN HERE>"
}
resource "aws_wafv2_web_acl" "dash" {
  name        = "example"
  description = "WAF for the app — managed rules"
  scope       = "REGIONAL"
  default_action {
    allow {}
  }
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "example"
    sampled_requests_enabled   = false
  }
}
resource "aws_codeartifact_repository" "length" {
  domain      = "example"
  repository  = "example"
  description = "${local.long}a"
}
resource "aws_scheduler_schedule" "space" {
  name                = "example"
  group_name          = "my group"
  schedule_expression = "rate(30 days)"
  flexible_time_window {
    mode = "OFF"
  }
  target {
    arn      = "arn:aws:sqs:us-east-1:123456789012:example"
    role_arn = aws_iam_role.pattern.arn
  }
}
resource "aws_lexv2models_bot" "range" {
  name                        = "example"
  role_arn                    = aws_iam_role.pattern.arn
  idle_session_ttl_in_seconds = 59
  data_privacy {
    child_directed = false
  }
}

# On the limit, or not a problem
resource "aws_iam_policy" "fits" {
  name        = "fits"
  description = local.long
  policy      = aws_iam_policy.length.policy
}
resource "aws_iam_role" "ignored" {
  name = "ignored"
  # tfpf:ignore tf-api-limit
  description        = "Role for the app — read only"
  assume_role_policy = local.trust
}

# The models of the AWS API do not mention these limits. AWS turned these down too (2026-12-29)
resource "aws_security_group" "apostrophe" {
  name        = "example"
  description = "Traffic from the company's office"
}
resource "aws_db_subnet_group" "japanese" {
  name        = "example"
  description = "本番用"
  subnet_ids  = ["subnet-0123456789abcdef0", "subnet-0123456789abcdef1"]
}
resource "aws_lb_listener" "redirect" {
  load_balancer_arn = "arn:aws:elasticloadbalancing:us-east-1:123456789012:loadbalancer/app/example/0123456789abcdef"
  port              = 80
  protocol          = "HTTP"
  default_action {
    type = "redirect"
    redirect {
      status_code = "HTTP_301"
      path        = "new"
    }
  }
}

# These are fine, though the schema of CloudFormation or the model of the API says that they are not
resource "aws_cognito_user_pool_client" "parentheses" {
  name         = "web (dev)"
  user_pool_id = "us-east-1_example12"
}
resource "aws_elasticache_subnet_group" "latin" {
  name        = "example"
  description = "Équipe données"
  subnet_ids  = ["subnet-0123456789abcdef0"]
}
