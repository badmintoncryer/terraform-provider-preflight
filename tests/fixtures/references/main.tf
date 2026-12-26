provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
resource "aws_sqs_queue" "q" {
  name = "q"
}
data "aws_iam_policy_document" "send" {
  statement {
    actions   = ["sqs:SendMessage"]
    resources = [aws_sqs_queue.q.arn]
    principals {
      type        = "Service"
      identifiers = ["events.amazonaws.com"]
    }
  }
}
# queue_url is given an ARN
resource "aws_sqs_queue_policy" "arn" {
  queue_url = aws_sqs_queue.q.arn
  policy    = data.aws_iam_policy_document.send.json
}
resource "aws_sqs_queue_policy" "url" {
  queue_url = aws_sqs_queue.q.id
  policy    = data.aws_iam_policy_document.send.json
}
