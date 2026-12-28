# Only the certificate "wrong" fails: a requested one needs validation_method or certificate_authority_arn.
# validation_method is decided by AWS when it is not written, so the plan says "known after apply" for "wrong" and for "unknown" alike.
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

variable "method" {
  type    = string
  default = null
}

resource "aws_sns_topic" "x" {}

resource "aws_acm_certificate" "wrong" {
  domain_name = "example.com"
}

resource "aws_acm_certificate" "validated" {
  domain_name       = "example.com"
  validation_method = "DNS"
}

resource "aws_acm_certificate" "private" {
  domain_name               = "example.com"
  certificate_authority_arn = "arn:aws:acm-pca:us-east-1:123456789012:certificate-authority/12345678-1234-1234-1234-123456789012"
}

resource "aws_acm_certificate" "unknown" {
  domain_name       = "example.com"
  validation_method = aws_sns_topic.x.name == "x" ? "DNS" : "EMAIL"
}

resource "aws_acm_certificate" "unknown_domain" {
  domain_name = aws_sns_topic.x.id
}

# The plan does not say that the variable is null, so the rule stays quiet
resource "aws_acm_certificate" "variable" {
  domain_name       = "example.com"
  validation_method = var.method
}

resource "aws_acm_certificate" "imported" {
  private_key      = "key"
  certificate_body = "body"
}

resource "aws_acm_certificate" "imported_write_only" {
  private_key_wo         = "key"
  private_key_wo_version = 1
  certificate_body       = "body"
}

# These two are in state.json, and only their tags change
resource "aws_acm_certificate" "imported_before" {
  private_key      = "key"
  certificate_body = "body"
  tags             = { a = "b" }
}

resource "aws_acm_certificate" "requested_before" {
  domain_name = "example.com"
  tags        = { a = "b" }
}
