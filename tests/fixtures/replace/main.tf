provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}

# In the state with port 80, so both are replaced. The first one is destroyed before the new one is created.
resource "aws_lb_target_group" "gone" {
  name     = "gone"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
# This one is still there when the create fails
resource "aws_lb_target_group" "kept" {
  name     = "kept"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  lifecycle { create_before_destroy = true }
  health_check {
    interval = 10
    timeout  = 20
  }
}
# Created for the first time, so there is nothing to lose
resource "aws_lb_target_group" "new" {
  name     = "new"
  port     = 443
  protocol = "HTTPS"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
