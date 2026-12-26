provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
variable "t" { default = 20 }
resource "aws_lb_target_group" "a" {
  for_each = toset(["x", "y"])
  name     = "a-${each.key}"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-12345678"
  dynamic "health_check" {
    for_each = [1]
    content {
      interval = 10
      timeout  = var.t
    }
  }
}
resource "aws_s3_object" "o" {
  bucket  = "my-bucket"
  key     = "a.txt"
  content = "a"
  tags    = { for i in range(11) : "k${i}" => "v" }
}
