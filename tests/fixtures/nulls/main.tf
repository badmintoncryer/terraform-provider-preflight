# 公開モジュールによくある形。変数の既定値は null なので、書かれていないのと同じ。何も指摘しないこと。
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
module "queue" { source = "./queue" }
# 同じ形でも、本当に落ちる値は指摘する
module "bad" {
  source              = "./queue"
  deduplication_scope = "queue"
}
