variable "timeout" {}
resource "aws_lb_target_group" "t" {
  name     = "t-${var.timeout}"
  port     = 80
  protocol = "HTTP"
  vpc_id   = "vpc-12345678"
  health_check {
    interval = 10
    timeout  = var.timeout
  }
}
