# Shapes that are common in public configurations. Each of them once stopped a run for no good reason, except the one named wrong
terraform {
  required_providers {
    aws = { source = "hashicorp/aws" }
  }
}
provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
resource "aws_iam_role" "r" {
  name               = "r"
  assume_role_policy = jsonencode({ Version = "2012-10-17", Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = "ecs-tasks.amazonaws.com" } }] })
}
resource "aws_ecr_repository" "r" { name = "app" }
resource "aws_lb_target_group" "t" {
  name        = "t"
  port        = 80
  protocol    = "HTTP"
  target_type = "ip"
  vpc_id      = "vpc-12345678"
}
resource "aws_ecs_task_definition" "t" {
  family                   = "t"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = 256
  memory                   = 512
  execution_role_arn       = aws_iam_role.r.arn
  container_definitions    = jsonencode([{ name = "app", image = "${aws_ecr_repository.r.repository_url}:latest", portMappings = [{ containerPort = 80 }] }])
}
resource "aws_ecs_service" "s" {
  name            = "s"
  cluster         = "c"
  task_definition = aws_ecs_task_definition.t.arn
  desired_count   = 1
  launch_type     = "FARGATE"
  network_configuration { subnets = ["subnet-12345678"] }
  load_balancer {
    target_group_arn = aws_lb_target_group.t.arn
    container_name   = "app"
    container_port   = 80
  }
}
resource "aws_ssm_parameter" "p" {
  name  = "/p"
  type  = "SecureString"
  value = aws_iam_role.r.arn
}
resource "aws_s3_bucket" "b" { bucket = "example-bucket-1234567" }
resource "aws_s3_bucket_lifecycle_configuration" "b" {
  bucket = aws_s3_bucket.b.id
  rule {
    id     = "x"
    status = "Enabled"
    filter {}
    expiration { expired_object_delete_marker = true }
  }
}
resource "aws_kms_key" "k" {}
resource "aws_elasticache_replication_group" "g" {
  replication_group_id       = "g"
  description                = "g"
  node_type                  = "cache.t4g.micro"
  num_cache_clusters         = 1
  at_rest_encryption_enabled = true
  transit_encryption_enabled = true
  kms_key_id                 = aws_kms_key.k.arn
}
resource "aws_cognito_user_pool" "p" { name = "p" }
resource "aws_cognito_resource_server" "s" {
  identifier   = "api"
  name         = "api"
  user_pool_id = aws_cognito_user_pool.p.id
  scope {
    scope_name        = "read"
    scope_description = "read"
  }
}
resource "aws_cognito_user_pool_client" "c" {
  name                                 = "c"
  user_pool_id                         = aws_cognito_user_pool.p.id
  generate_secret                      = true
  allowed_oauth_flows_user_pool_client = true
  allowed_oauth_flows                  = ["client_credentials"]
  allowed_oauth_scopes                 = ["api/read"]
  depends_on                           = [aws_cognito_resource_server.s]
}

# The image is not known until apply, but the name of the container is
resource "aws_ecs_service" "wrong" {
  name            = "wrong"
  cluster         = "c"
  task_definition = aws_ecs_task_definition.t.arn
  desired_count   = 1
  launch_type     = "FARGATE"
  network_configuration { subnets = ["subnet-12345678"] }
  load_balancer {
    target_group_arn = aws_lb_target_group.t.arn
    container_name   = "web"
    container_port   = 80
  }
}

# A path that may be null, next to the bucket that is used instead. The way terraform-aws-modules/lambda writes it
resource "terraform_data" "unknown" {}
resource "aws_lambda_function" "either" {
  function_name = "either"
  role          = aws_iam_role.r.arn
  handler       = "a.b"
  runtime       = "python3.13"
  filename      = terraform_data.unknown.id == "" ? "a.zip" : null
  s3_bucket     = "example-bucket-1234567"
  s3_key        = "a.zip"
}
resource "aws_cloudfront_origin_access_control" "o" {
  name                              = "o"
  origin_access_control_origin_type = "s3"
  signing_behavior                  = "always"
  signing_protocol                  = "sigv4"
}
resource "aws_cloudfront_distribution" "d" {
  enabled = true
  origin {
    domain_name              = aws_s3_bucket.b.bucket_regional_domain_name
    origin_access_control_id = aws_cloudfront_origin_access_control.o.id
    origin_id                = "s3"
  }
  default_cache_behavior {
    target_origin_id       = "s3"
    viewer_protocol_policy = "redirect-to-https"
    allowed_methods        = ["GET", "HEAD"]
    cached_methods         = ["GET", "HEAD"]
    cache_policy_id        = "658327ea-f89d-4fab-a63d-7e88639e58f6"
  }
  restrictions {
    geo_restriction { restriction_type = "none" }
  }
  viewer_certificate { cloudfront_default_certificate = true }
}

# The provider does not send these
resource "aws_dynamodb_table" "demand" {
  name           = "demand"
  billing_mode   = "PAY_PER_REQUEST"
  hash_key       = "id"
  read_capacity  = 0
  write_capacity = 0
  attribute {
    name = "id"
    type = "S"
  }
  attribute {
    name = "kind"
    type = "S"
  }
  global_secondary_index {
    name            = "kind"
    hash_key        = "kind"
    projection_type = "ALL"
    read_capacity   = 1
    write_capacity  = 1
  }
}
resource "aws_sqs_queue" "plain" {
  name                        = "plain"
  fifo_queue                  = false
  content_based_deduplication = false
}
resource "aws_db_instance" "fixed" {
  identifier                  = "fixed"
  engine                      = "postgres"
  engine_version              = "17"
  instance_class              = "db.t4g.micro"
  allocated_storage           = 20
  max_allocated_storage       = 0
  username                    = "owner"
  manage_master_user_password = true
  skip_final_snapshot         = true
}
resource "aws_s3_bucket_replication_configuration" "copy" {
  bucket = aws_s3_bucket.b.id
  role   = aws_iam_role.r.arn
  rule {
    status = "Enabled"
    filter { prefix = "a/" }
    delete_marker_replication { status = "Disabled" }
    destination { bucket = "arn:aws:s3:::example-bucket-7654321" }
  }
}

# A document that is not known until apply
resource "aws_ssm_document" "session" {
  name          = "session"
  document_type = "Session"
  content       = <<-DOC
    {
      "schemaVersion": "1.0",
      "sessionType": "Standard_Stream",
      "inputs": { "kmsKeyId": "${aws_kms_key.primary.arn}" }
    }
  DOC
}

# The other Region, and things that this Region does not have
provider "aws" {
  alias                       = "west"
  region                      = "us-west-2"
  access_key                  = "x"
  secret_key                  = "x"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
resource "aws_kms_key" "primary" {
  multi_region = true
}
resource "aws_kms_replica_key" "west" {
  provider        = aws.west
  primary_key_arn = aws_kms_key.primary.arn
}
resource "aws_vpc_endpoint" "west" {
  provider          = aws.west
  vpc_id            = "vpc-12345678"
  service_name      = "com.amazonaws.us-west-2.sts"
  vpc_endpoint_type = "Interface"
}
resource "aws_inspector_resource_group" "g" {
  tags = { a = "b" }
}
resource "aws_inspector_assessment_target" "t" {
  name               = "t"
  resource_group_arn = aws_inspector_resource_group.g.arn
}
resource "aws_inspector_assessment_template" "t" {
  name               = "t"
  target_arn         = aws_inspector_assessment_target.t.arn
  duration           = 3600
  rules_package_arns = ["arn:aws:inspector:us-east-1:316112463485:rulespackage/0-gEjTy7T7"]
}
resource "aws_cloudwatch_event_rule" "weekly" {
  name                = "weekly"
  schedule_expression = "rate(7 days)"
}
resource "aws_cloudwatch_event_target" "inspect" {
  rule     = aws_cloudwatch_event_rule.weekly.name
  arn      = aws_inspector_assessment_template.t.arn
  role_arn = aws_iam_role.r.arn
}

# Two unknown values are not the same value
resource "aws_batch_compute_environment" "c" {
  for_each = toset(["a", "b"])
  name     = each.key
  type     = "MANAGED"
  compute_resources {
    type               = "FARGATE"
    max_vcpus          = 4
    subnets            = ["subnet-12345678"]
    security_group_ids = ["sg-12345678"]
  }
}
locals {
  environments = { 0 = "a", 1 = "b" }
}
resource "aws_batch_job_queue" "q" {
  name     = "q"
  state    = "ENABLED"
  priority = 1
  dynamic "compute_environment_order" {
    for_each = local.environments
    content {
      order               = compute_environment_order.key
      compute_environment = aws_batch_compute_environment.c[compute_environment_order.value].arn
    }
  }
}
resource "aws_route53_zone" "z" {
  name = "example.org"
}
resource "aws_route53_record" "short" {
  zone_id = aws_route53_zone.z.zone_id
  name    = "www"
  type    = "A"
  ttl     = 60
  records = ["192.0.2.1"]
}
resource "aws_apigatewayv2_api" "http" {
  name          = "http"
  protocol_type = "HTTP"
}
resource "aws_apigatewayv2_stage" "http" {
  api_id = aws_apigatewayv2_api.http.id
  name   = "$default"
  default_route_settings {
    logging_level          = "INFO"
    throttling_burst_limit = 10
    throttling_rate_limit  = 10
  }
}

# One subnet is enough in a Local Zone
resource "aws_subnet" "local" {
  vpc_id            = "vpc-12345678"
  cidr_block        = "10.0.1.0/24"
  availability_zone = "us-east-1-bos-1a"
}
resource "aws_lb" "local" {
  name               = "local"
  load_balancer_type = "application"
  subnets            = [aws_subnet.local.id]
}
resource "aws_s3_bucket_versioning" "b" {
  bucket = aws_s3_bucket.b.id
  versioning_configuration { status = "Enabled" }
}

# The older form of an EC2 action, and a zone that only a VPC sees
resource "aws_cloudwatch_metric_alarm" "reboot" {
  alarm_name          = "reboot"
  comparison_operator = "GreaterThanOrEqualToThreshold"
  evaluation_periods  = 1
  metric_name         = "StatusCheckFailed_Instance"
  namespace           = "AWS/EC2"
  period              = 60
  statistic           = "Maximum"
  threshold           = 1
  alarm_actions       = ["arn:aws:swf:us-east-1:123456789012:action/actions/AWS_EC2.InstanceId.Reboot/1.0"]
}
resource "aws_route53_zone" "private" {
  name = "corp"
  vpc { vpc_id = "vpc-12345678" }
}

# Names and ports that are not known yet, although the text around them is
resource "aws_ecs_task_definition" "named" {
  family                   = "named"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = 256
  memory                   = 512
  container_definitions = jsonencode([{
    name         = "${var.app}-web"
    image        = "${aws_ecr_repository.r.repository_url}:1"
    portMappings = [{ containerPort = var.port }]
  }])
}
variable "app" {
  type    = string
  default = "shop"
}
variable "port" {
  type    = number
  default = 8080
}
resource "aws_ecs_service" "named" {
  name            = "named"
  cluster         = "c"
  task_definition = aws_ecs_task_definition.named.arn
  launch_type     = "FARGATE"
  network_configuration { subnets = ["subnet-12345678"] }
  load_balancer {
    target_group_arn = aws_lb_target_group.t.arn
    container_name   = "${var.app}-web"
    container_port   = var.port
  }
}
resource "aws_ecs_task_definition" "elsewhere" {
  family                = "elsewhere"
  container_definitions = local.containers
}
locals {
  containers = jsonencode([for n in ["a"] : { name = n, image = aws_ecr_repository.r.repository_url, memory = 128 }])
}

# The provider sends this for TCP and TLS only
resource "aws_lb_target_group" "health" {
  name     = "health"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-12345678"
  target_health_state {
    enable_unhealthy_connection_termination = true
  }
}

# The policy of a key, in a resource of its own
resource "aws_kms_key" "dnssec" {
  customer_master_key_spec = "ECC_NIST_P256"
  key_usage                = "SIGN_VERIFY"
}
resource "aws_kms_key_policy" "dnssec" {
  key_id = aws_kms_key.dnssec.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect    = "Allow"
        Action    = "kms:*"
        Resource  = "*"
        Principal = { AWS = "arn:aws:iam::123456789012:root" }
      },
      {
        Effect    = "Allow"
        Action    = ["kms:DescribeKey", "kms:GetPublicKey", "kms:Sign", "kms:CreateGrant"]
        Resource  = "*"
        Principal = { Service = "dnssec-route53.amazonaws.com" }
      },
    ]
  })
}
resource "aws_route53_key_signing_key" "k" {
  name                       = "key"
  hosted_zone_id             = aws_route53_zone.z.zone_id
  key_management_service_arn = aws_kms_key.dnssec.arn
}
