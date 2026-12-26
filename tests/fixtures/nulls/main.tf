# Common in public modules: the variables default to null, which is the same as not written. Nothing should be reported.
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
# Written the same way, but a value that really fails is reported
module "bad" {
  source              = "./queue"
  deduplication_scope = "queue"
}
