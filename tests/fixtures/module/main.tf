provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
module "svc" {
  source   = "./m"
  for_each = { a = 20, b = 5 }
  timeout  = each.value
}
resource "aws_sqs_queue" "tokyo" {
  region                     = "ap-northeast-1"
  name                       = "q"
  visibility_timeout_seconds = 30
}
resource "aws_lambda_function" "f" {
  function_name = "f"
  role          = "arn:aws:iam::123456789012:role/x"
  runtime       = "python3.13"
  handler       = "a.b"
  s3_bucket     = "b"
  s3_key        = "k"
  timeout       = 300
}
resource "aws_lambda_event_source_mapping" "m" {
  event_source_arn = aws_sqs_queue.q.arn
  function_name    = aws_lambda_function.f.arn
}
resource "aws_sqs_queue" "q" {
  name                       = "q"
  visibility_timeout_seconds = 30
}
