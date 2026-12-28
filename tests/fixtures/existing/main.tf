provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}

# AWS took the version when the cluster was created. Only the tag changes
resource "aws_eks_cluster" "old" {
  name     = "old"
  role_arn = "arn:aws:iam::123456789012:role/eks"
  version  = "1.29"
  vpc_config { subnet_ids = ["subnet-0123456789abcdef0", "subnet-0123456789abcdef1"] }
  tags = { Team = "b" }
}
# The same version in a cluster that does not exist yet
resource "aws_eks_cluster" "new" {
  name     = "new"
  role_arn = "arn:aws:iam::123456789012:role/eks"
  version  = "1.29"
  vpc_config { subnet_ids = ["subnet-0123456789abcdef0", "subnet-0123456789abcdef1"] }
}
# Exists with a timeout of 5, so the problem comes with this change
resource "aws_lb_target_group" "slower" {
  name     = "slower"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-0123456789abcdef0"
  health_check {
    interval = 10
    timeout  = 20
  }
}
