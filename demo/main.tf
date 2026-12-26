# PR の画面で、該当の行に指摘が出るかを見るための例。取り込まずに閉じる。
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

resource "aws_lb_target_group" "app" {
  name     = "app"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}

resource "aws_sqs_queue" "jobs" {
  name                = "jobs"
  deduplication_scope = "queue"
}
