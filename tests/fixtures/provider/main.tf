terraform {
  required_providers {
    aws       = { source = "hashicorp/aws", version = ">= 6.0" }
    preflight = { source = "badmintoncryer/preflight" }
  }
}
data "preflight_check" "this" {}

provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
variable "timeout" { type = number }
resource "terraform_data" "made" {}
resource "aws_lb_target_group" "app" {
  name     = "app"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = var.timeout
  }
}
