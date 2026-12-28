# preflight Provider

For AWS on Terraform: finds out that AWS will reject a setting before the old resource is destroyed, and before the change is merged.

The provider checks your configuration on every `terraform plan` and `terraform apply`, together with the
[hashicorp/aws](https://registry.terraform.io/providers/hashicorp/aws/latest) provider. It creates nothing, never calls AWS itself and has
no settings. All you need is the `preflight_check` data source.

## Example Usage

```terraform
terraform {
  required_providers {
    preflight = {
      source = "badmintoncryer/preflight"
    }
  }
}

data "preflight_check" "this" {}
```

Use it once, in the root module. Terraform allows one `required_providers` block per module, so if you already have one, add only the
`preflight` entry to it.
