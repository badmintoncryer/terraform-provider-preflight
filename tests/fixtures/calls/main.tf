# AWS calls inside a state machine and a schedule. AWS turned down what is wrong on purpose here, or made the call fail when it ran, and
# took the rest (2026-12-30). The provider asks AWS about a definition only when all of it is known in the plan, and here it is not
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
resource "aws_iam_role" "app" {
  name               = "example"
  assume_role_policy = jsonencode({ Version = "2012-10-17", Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = ["states.amazonaws.com", "scheduler.amazonaws.com"] } }] })
}
resource "aws_sqs_queue" "jobs" {
  name = "example"
}

resource "aws_sfn_state_machine" "good" {
  name     = "good"
  role_arn = aws_iam_role.app.arn
  definition = jsonencode({
    StartAt = "Store"
    States = {
      Store = {
        Type       = "Task"
        Resource   = "arn:aws:states:::aws-sdk:ssm:putParameter"
        Parameters = { Name = "/example", "Value.$" = "$.value", Type = "String", KeyId = aws_iam_role.app.arn }
        Next       = "Stop"
      }
      Stop = {
        Type       = "Task"
        Resource   = "arn:aws:states:::aws-sdk:rds:stopDBCluster"
        Parameters = { DbClusterIdentifier = "example" }
        Next       = "Send"
      }
      Send = {
        Type       = "Task"
        Resource   = "arn:aws:states:::sqs:sendMessage"
        Parameters = { QueueUrl = aws_sqs_queue.jobs.id, MessageBody = { id = 1 } }
        End        = true
      }
    }
  })
}
resource "aws_sfn_state_machine" "bad" {
  name     = "bad"
  role_arn = aws_iam_role.app.arn
  definition = jsonencode({
    StartAt = "Stop"
    States = {
      Stop = {
        Type       = "Task"
        Resource   = "arn:aws:states:::aws-sdk:rds:stopDBCluster"
        Parameters = { DBClusterIdentifier = "example" }
        Next       = "Send"
      }
      Send = {
        Type       = "Task"
        Resource   = "arn:aws:states:::sqs:sendMessage"
        Parameters = { QueueUrl = aws_sqs_queue.jobs.id, MessageBody = "x", DelaySeconds = "5" }
        End        = true
      }
    }
  })
}
resource "aws_sfn_state_machine" "text" {
  name       = "text"
  role_arn   = aws_iam_role.app.arn
  definition = <<-JSON
    {
      "QueryLanguage": "JSONata",
      "StartAt": "Fine",
      "States": {
        "Fine": {
          "Type": "Task",
          "Resource": "arn:aws:states:::aws-sdk:ssm:putParameter",
          "Arguments": { "Name": "/example", "Value": "{% $states.input.value %}", "KeyId": "${aws_iam_role.app.arn}", "Tags": ${jsonencode([{ Key = "a", Value = "b" }])} },
          "Next": "Keep"
        },
        "Keep": {
          "Type": "Task",
          "Resource": "arn:aws:states:::aws-sdk:cloudwatchlogs:putRetentionPolicy",
          "Arguments": { "LogGroupName": "example", "RetentionInDays": "7" },
          "End": true
        }
      }
    }
  JSON
}
resource "aws_scheduler_schedule" "good" {
  name                = "good"
  schedule_expression = "rate(1 day)"
  flexible_time_window { mode = "OFF" }
  target {
    arn      = "arn:aws:scheduler:::aws-sdk:ec2:stopInstances"
    role_arn = aws_iam_role.app.arn
    input    = jsonencode({ InstanceIds = ["i-0123456789abcdef0"] })
  }
}
resource "aws_scheduler_schedule" "bad" {
  name                = "bad"
  schedule_expression = "rate(1 day)"
  flexible_time_window { mode = "OFF" }
  target {
    arn      = "arn:aws:scheduler:::aws-sdk:ec2:stopInstances"
    role_arn = aws_iam_role.app.arn
    input    = jsonencode({ instanceIds = ["i-0123456789abcdef0"] })
  }
}
resource "aws_scheduler_schedule" "late" {
  name                = "late"
  schedule_expression = "rate(1 day)"
  flexible_time_window { mode = "OFF" }
  target {
    arn      = "arn:aws:scheduler:::aws-sdk:ssm:putParameter"
    role_arn = aws_iam_role.app.arn
    input    = jsonencode({ Name = "/example", Value = "v", Type = "string" })
  }
}
