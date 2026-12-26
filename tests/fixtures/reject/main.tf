terraform {
  required_providers { aws = { source = "hashicorp/aws", version = ">= 6.0" } }
}
variable "region" { default = "us-east-1" }
variable "account" { default = "123456789012" }
provider "aws" {
  region                      = var.region
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
resource "aws_vpc" "v" { cidr_block = "10.99.0.0/24" }
resource "aws_iam_role" "r" {
  name               = "example"
  assume_role_policy = jsonencode({ Version = "2012-10-17", Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = ["ecs-tasks.amazonaws.com", "events.amazonaws.com", "batch.amazonaws.com"] } }] })
}
resource "aws_apigatewayv2_api" "h" {
  name          = "example"
  protocol_type = "HTTP"
}
resource "aws_cloudwatch_event_rule" "e" {
  name                = "example"
  schedule_expression = "rate(7 days)"
  state               = "DISABLED"
}
resource "aws_cloudwatch_log_group" "g" { name = "example" }
resource "aws_ssm_maintenance_window" "w" {
  name     = "example"
  schedule = "cron(0 16 ? * TUE *)"
  duration = 3
  cutoff   = 1
  enabled  = false
}
resource "aws_s3_bucket" "b" {
  bucket_prefix = "example-"
  force_destroy = true
}
resource "aws_acm_certificate" "domain" {
  domain_name       = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.example.com"
  validation_method = "DNS"
}
resource "aws_batch_job_definition" "memory" {
  name                  = "example"
  type                  = "container"
  platform_capabilities = ["FARGATE"]
  container_properties = jsonencode({
    image            = "busybox"
    executionRoleArn = "arn:aws:iam::${var.account}:role/pfcheck"
    resourceRequirements = [
      { type = "VCPU", value = "0.25" }, { type = "MEMORY", value = "8192" }
    ]
  })
}
resource "aws_ecs_task_definition" "secret" {
  family = "example-secret"
  container_definitions = jsonencode([{
    name    = "a", image = "busybox", memory = 128
    secrets = [{ name = "S", valueFrom = "arn:aws:ssm:us-east-1:${var.account}:parameter/s" }]
  }])
}
resource "aws_ecs_task_definition" "ipc" {
  family                   = "example-ipc"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = 256
  memory                   = 512
  ipc_mode                 = "host"
  container_definitions    = jsonencode([{ name = "a", image = "busybox" }])
}
resource "aws_ecs_task_definition" "cpu" {
  family                   = "example-cpu"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = 256
  memory                   = 512
  container_definitions    = jsonencode([{ name = "a", image = "busybox", cpu = 1024 }])
}
resource "aws_lb_target_group" "timeout" {
  name     = "example"
  port     = 80
  protocol = "HTTP"
  vpc_id   = aws_vpc.v.id
  health_check {
    interval = 10
    timeout  = 20
  }
}
resource "aws_cloudwatch_event_target" "role" {
  rule = aws_cloudwatch_event_rule.e.name
  arn  = "arn:aws:states:us-east-1:${var.account}:stateMachine:x"
}
resource "aws_iam_role_policy" "size" {
  role = aws_iam_role.r.name
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "s3:GetObject",
    Resource = [for i in range(300) : "arn:aws:s3:::data-lake-landing-zone-${i}/year=*/month=*/*"] }]
  })
}
resource "aws_cloudwatch_log_metric_filter" "bracket" {
  name           = "pfcheck"
  log_group_name = aws_cloudwatch_log_group.g.name
  pattern        = "[time, level=ERROR, msg"
  metric_transformation {
    name      = "a"
    namespace = "pfcheck"
    value     = "1"
  }
}
resource "aws_apigatewayv2_route" "key" {
  api_id           = aws_apigatewayv2_api.h.id
  route_key        = "GET /x"
  api_key_required = true
}
resource "aws_apigatewayv2_authorizer" "issuer" {
  api_id           = aws_apigatewayv2_api.h.id
  name             = "pfcheck"
  authorizer_type  = "JWT"
  identity_sources = ["$request.header.Authorization"]
  jwt_configuration {
    audience = ["a"]
    issuer   = "http://example.com"
  }
}
resource "aws_apigatewayv2_integration" "timeout" {
  api_id               = aws_apigatewayv2_api.h.id
  integration_type     = "HTTP_PROXY"
  integration_method   = "GET"
  integration_uri      = "https://example.com"
  timeout_milliseconds = 60000
}
resource "aws_sqs_queue" "dlq" { name = "example-d" }
resource "aws_sqs_queue" "redrive" {
  depends_on     = [aws_sqs_queue.dlq]
  name           = "example"
  redrive_policy = jsonencode({ deadLetterTargetArn = "arn:aws:sqs:${var.region}:${var.account}:example-d", maxReceiveCount = 5000 })
}
resource "aws_ssm_maintenance_window_target" "type" {
  window_id     = aws_ssm_maintenance_window.w.id
  resource_type = "RESOURCE_GROUP"
  targets {
    key    = "resource-groups:ResourceTypeFilters"
    values = ["AWS::EC2::Instance"]
  }
}
resource "aws_s3_object" "tags" {
  bucket  = aws_s3_bucket.b.id
  key     = "a.txt"
  content = "a"
  tags    = { for i in range(11) : "k${i}" => "v" }
}
