provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}

resource "aws_lb_target_group" "line" {
  name     = "line"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    # tfpf:ignore pf-elbv2-hc-timeout-interval  (the reason can follow)
    timeout  = 20
  }
}
resource "aws_lb_target_group" "same" {
  name     = "same"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20 # tfpf:ignore pf-elbv2-hc-timeout-interval
  }
}
# About this group
# tfpf:ignore pf-elbv2-hc-timeout-interval
resource "aws_lb_target_group" "whole" {
  name     = "whole"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
# tfpf:ignore pf-some-other-rule
resource "aws_lb_target_group" "other" {
  name     = "other"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
# tfpf:ignore
resource "aws_lb_target_group" "no-id" {
  name     = "no-id"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
