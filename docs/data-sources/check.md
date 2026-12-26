# preflight_check (Data Source)

Stops `terraform plan` and `terraform apply` on settings that AWS would reject during the apply. Findings name the attribute, the file and
the line. When a replacement would fail after the old resource is destroyed, the message says so.

It runs `terraform plan` a second time to see the full result, which takes a few seconds. If that is not possible, the run stops with
`Not checked:` and the reason.

## Example Usage

```terraform
data "preflight_check" "this" {}
```

Skip a rule in one place with a comment, on the line above or above the resource:

```terraform
resource "aws_lb_target_group" "app" {
  # ...
  health_check {
    interval = 10
    # tfpf:ignore pf-elbv2-hc-timeout-interval
    timeout  = 20
  }
}
```

Skip it everywhere, or only warn:

```terraform
data "preflight_check" "this" {
  exclude = ["pf-elbv2-hc-timeout-interval"]
  enforce = false
}
```

## Argument Reference

- `exclude` - (Optional) List of rule ids to skip.
- `enforce` - (Optional) Set to `false` to get warnings instead of stopping the run. Defaults to `true`.

Do not set `depends_on`: Terraform would then put the check off until the apply. Nothing is checked with `-target`, on destroy, or in
`terraform test`.
