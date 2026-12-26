variable "content_based_deduplication" { default = null }
variable "deduplication_scope" { default = null }
variable "throughput" { default = {} }
resource "aws_sqs_queue" "q" {
  content_based_deduplication = var.content_based_deduplication
  deduplication_scope         = var.deduplication_scope
}
resource "aws_dynamodb_table" "t" {
  name           = "example"
  billing_mode   = "PAY_PER_REQUEST"
  hash_key       = "id"
  read_capacity  = lookup(var.throughput, "read", null)
  write_capacity = lookup(var.throughput, "write", null)
  point_in_time_recovery {
    enabled                 = false
    recovery_period_in_days = lookup(var.throughput, "days", null)
  }
  attribute {
    name = "id"
    type = "S"
  }
}
