# id and name of launch_template are attributes that AWS may fill in, so the plan says "known after apply" whether or not they are written.
# Inside a dynamic block, the plan does not say what is written either.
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

resource "aws_launch_template" "x" {
  name_prefix = "example-"
}

locals {
  id = true ? try(aws_launch_template.x.id, null) : ""
}

resource "aws_eks_node_group" "written" {
  cluster_name  = "example"
  node_role_arn = "arn:aws:iam::123456789012:role/example"
  subnet_ids    = ["subnet-0123456789abcdef0"]
  scaling_config {
    desired_size = 1
    max_size     = 1
    min_size     = 1
  }
  launch_template {
    id      = aws_launch_template.x.id
    version = aws_launch_template.x.latest_version
  }
}

# The way terraform-aws-modules/eks writes it
resource "aws_eks_node_group" "written_dynamic" {
  cluster_name  = "example"
  node_role_arn = "arn:aws:iam::123456789012:role/example"
  subnet_ids    = ["subnet-0123456789abcdef0"]
  scaling_config {
    desired_size = 1
    max_size     = 1
    min_size     = 1
  }
  dynamic "launch_template" {
    for_each = [1]
    content {
      id      = local.id
      version = try(aws_launch_template.x.default_version, "$Default")
    }
  }
}

# Neither id nor name
resource "aws_eks_node_group" "missing" {
  cluster_name  = "example"
  node_role_arn = "arn:aws:iam::123456789012:role/example"
  subnet_ids    = ["subnet-0123456789abcdef0"]
  scaling_config {
    desired_size = 1
    max_size     = 1
    min_size     = 1
  }
  launch_template {
    version = "1"
  }
}

resource "aws_eks_node_group" "missing_dynamic" {
  cluster_name  = "example"
  node_role_arn = "arn:aws:iam::123456789012:role/example"
  subnet_ids    = ["subnet-0123456789abcdef0"]
  scaling_config {
    desired_size = 1
    max_size     = 1
    min_size     = 1
  }
  dynamic "launch_template" {
    for_each = [1]
    content {
      version = "1"
    }
  }
}
