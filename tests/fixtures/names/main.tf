provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  allowed_account_ids         = ["123456789012"]
  skip_metadata_api_check     = true
}
# Resources that are another name of a usual one, that make the same thing, or that add to one. bad breaks a rule, good is the same without the fault

# aws_alb is aws_lb
resource "aws_vpc" "v" {
  cidr_block = "10.0.0.0/16"
}
resource "aws_subnet" "s" {
  count             = 2
  vpc_id            = aws_vpc.v.id
  cidr_block        = "10.0.${count.index}.0/24"
  availability_zone = "us-east-1${count.index == 0 ? "a" : "b"}"
}
resource "aws_alb" "good" {
  name            = "good"
  security_groups = [aws_security_group.good.id]
  subnets         = aws_subnet.s[*].id
}
resource "aws_alb_target_group" "bad" {
  name        = "bad"
  target_type = "lambda"
}
resource "aws_alb_target_group_attachment" "bad" {
  count            = 2
  target_group_arn = aws_alb_target_group.bad.arn
  target_id        = "arn:aws:lambda:us-east-1:123456789012:function:f${count.index}"
}
resource "aws_alb_target_group" "good" {
  name     = "good"
  port     = 80
  protocol = "HTTP"
  vpc_id   = aws_vpc.v.id
}
resource "aws_alb_listener" "good" {
  load_balancer_arn = aws_alb.good.arn
  port              = 80
  protocol          = "HTTP"
  default_action {
    type             = "forward"
    target_group_arn = aws_alb_target_group.good.arn
  }
}
resource "aws_alb_listener" "bad" {
  load_balancer_arn = aws_alb.good.arn
  port              = 443
  protocol          = "HTTPS"
  certificate_arn   = "arn:aws:acm:us-west-2:123456789012:certificate/00000000-0000-0000-0000-000000000000"
  default_action {
    type             = "forward"
    target_group_arn = aws_alb_target_group.good.arn
  }
}

# One rule here is one for each source in CloudFormation
resource "aws_security_group" "good" {
  name   = "good"
  vpc_id = aws_vpc.v.id
}
resource "aws_security_group_rule" "bad_ports" {
  type              = "ingress"
  security_group_id = aws_security_group.good.id
  protocol          = "tcp"
  from_port         = 443
  to_port           = 80
  cidr_blocks       = ["10.0.0.0/8", "172.16.0.0/12"]
}
resource "aws_security_group_rule" "bad_icmp" {
  type              = "egress"
  security_group_id = aws_security_group.good.id
  protocol          = "icmp"
  from_port         = 300
  to_port           = 0
  self              = true
}
resource "aws_security_group_rule" "good" {
  for_each          = toset(["ingress", "egress"])
  type              = each.key
  security_group_id = aws_security_group.good.id
  protocol          = "all"
  from_port         = 0
  to_port           = 0
  cidr_blocks       = ["0.0.0.0/0"]
  ipv6_cidr_blocks  = ["::/0"]
}
resource "aws_security_group_rule" "good_group" {
  type                     = "ingress"
  security_group_id        = aws_security_group.good.id
  protocol                 = "tcp"
  from_port                = 80
  to_port                  = 80
  source_security_group_id = aws_security_group.good.id
}
resource "aws_default_security_group" "bad" {
  vpc_id = aws_vpc.v.id
  ingress {
    protocol    = "icmp"
    from_port   = 300
    to_port     = 0
    cidr_blocks = ["10.0.0.0/8"]
  }
  ingress {
    protocol        = "tcp"
    from_port       = 0
    to_port         = 65535
    security_groups = [aws_security_group.good.id]
  }
}

# An instance of a cluster is a DB instance
resource "aws_rds_cluster" "good" {
  cluster_identifier          = "good"
  engine                      = "aurora-postgresql"
  master_username             = "someone"
  manage_master_user_password = true
  skip_final_snapshot         = true
}
resource "aws_rds_cluster_instance" "bad" {
  cluster_identifier  = aws_rds_cluster.good.id
  engine              = aws_rds_cluster.good.engine
  instance_class      = "db.r6g.large"
  monitoring_interval = 60
}
resource "aws_rds_cluster_instance" "good" {
  cluster_identifier                    = aws_rds_cluster.good.id
  engine                                = aws_rds_cluster.good.engine
  instance_class                        = "db.r6g.large"
  performance_insights_enabled          = true
  performance_insights_retention_period = 731
}

# Attachments add to the list of the role, wherever it is
data "aws_iam_policy_document" "trust" {
  statement {
    actions = ["sts:AssumeRole"]
    principals {
      type        = "Service"
      identifiers = ["ec2.amazonaws.com"]
    }
  }
}
resource "aws_iam_role" "good" {
  name               = "good"
  assume_role_policy = data.aws_iam_policy_document.trust.json
}
resource "aws_iam_role_policy_attachment" "good" {
  for_each   = toset(["AmazonSSMManagedInstanceCore", "CloudWatchAgentServerPolicy"])
  role       = aws_iam_role.good.name
  policy_arn = "arn:aws:iam::aws:policy/${each.key}"
}
resource "aws_iam_role_policy_attachment" "bad_reserved" {
  role       = aws_iam_role.good.name
  policy_arn = "arn:aws:iam::aws:policy/aws-service-role/AutoScalingServiceRolePolicy"
}
resource "aws_iam_role_policy_attachment" "bad_elsewhere" {
  role       = "made-elsewhere"
  policy_arn = "arn:aws-cn:iam::aws:policy/ReadOnlyAccess"
}
# What is unknown about the role says nothing about the policy that is attached to it
resource "aws_iam_role" "good_later" {
  name = "good-later"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Action    = "sts:AssumeRole"
      Principal = { Service = "events.amazonaws.com" }
      Condition = { ArnEquals = { "aws:SourceArn" = aws_sqs_queue.q.arn } }
    }]
  })
}
resource "aws_iam_policy" "bad" {
  name = "bad"
  policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "sqs:SendMessage", Resource = "orders" }]
  })
}
resource "aws_iam_role_policy_attachment" "good_later" {
  role       = aws_iam_role.good_later.name
  policy_arn = aws_iam_policy.bad.arn
}
resource "aws_iam_policy_attachment" "bad" {
  name       = "bad"
  roles      = [aws_iam_role.good.name, "made-elsewhere"]
  policy_arn = "arn:aws-cn:iam::aws:policy/ReadOnlyAccess"
}
resource "aws_iam_role" "bad_many" {
  name               = "bad-many"
  assume_role_policy = data.aws_iam_policy_document.trust.json
}
resource "aws_iam_role_policy_attachment" "many" {
  count      = 26
  role       = aws_iam_role.bad_many.name
  policy_arn = "arn:aws:iam::123456789012:policy/p${count.index}"
}

# The policies of a queue may be resources of their own
resource "aws_sqs_queue" "q" {
  name = "q"
}
resource "aws_sqs_queue_redrive_policy" "bad" {
  queue_url      = aws_sqs_queue.q.id
  redrive_policy = jsonencode({ deadLetterTargetArn = "arn:aws:sqs:us-east-1:123456789012:dlq.fifo", maxReceiveCount = 4 })
}

# Entries of a prefix list, and tags of a group
resource "aws_ec2_managed_prefix_list" "p" {
  name           = "p"
  address_family = "IPv4"
  max_entries    = 5
  entry {
    cidr = "10.0.0.0/8"
  }
}
resource "aws_ec2_managed_prefix_list_entry" "good" {
  prefix_list_id = aws_ec2_managed_prefix_list.p.id
  cidr           = "10.1.0.0/16"
}
resource "aws_ec2_managed_prefix_list_entry" "bad" {
  prefix_list_id = aws_ec2_managed_prefix_list.p.id
  cidr           = "2001:db8::/32"
}
resource "aws_launch_template" "t" {
  image_id      = "ami-0123456789abcdef0"
  instance_type = "t3.micro"
}
resource "aws_autoscaling_group" "g" {
  min_size           = 1
  max_size           = 1
  availability_zones = ["us-east-1a"]
  launch_template {
    id = aws_launch_template.t.id
  }
}
resource "aws_autoscaling_group_tag" "bad" {
  autoscaling_group_name = aws_autoscaling_group.g.name
  tag {
    key                 = "aws:owner"
    value               = "me"
    propagate_at_launch = true
  }
}

# A gateway endpoint takes route tables, which may be added later
resource "aws_vpc_endpoint" "good" {
  vpc_id       = aws_vpc.v.id
  service_name = "com.amazonaws.us-east-1.s3"
}
resource "aws_route_table" "r" {
  vpc_id = aws_vpc.v.id
}
resource "aws_vpc_endpoint_route_table_association" "good" {
  route_table_id  = aws_route_table.r.id
  vpc_endpoint_id = aws_vpc_endpoint.good.id
}

# The older SES
resource "aws_ses_domain_identity" "d" {
  domain = "example.com"
}
resource "aws_ses_domain_mail_from" "bad" {
  domain           = aws_ses_domain_identity.d.domain
  mail_from_domain = "bounce.example.org"
}

# A rule of a web ACL
resource "aws_wafv2_web_acl" "w" {
  name  = "w"
  scope = "REGIONAL"
  default_action {
    allow {}
  }
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "w"
    sampled_requests_enabled   = false
  }
  lifecycle {
    ignore_changes = [rule]
  }
}
resource "aws_wafv2_web_acl_rule" "bad" {
  count       = 2
  name        = "same"
  priority    = count.index
  web_acl_arn = aws_wafv2_web_acl.w.arn
  action {
    block {}
  }
  statement {
    geo_match_statement {
      country_codes = ["JP"]
    }
  }
  visibility_config {
    cloudwatch_metrics_enabled = false
    metric_name                = "same"
    sampled_requests_enabled   = false
  }
}
