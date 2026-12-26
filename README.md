# tf-preflight

For the Terraform AWS provider: catch settings that pass `terraform plan` but that AWS rejects at `terraform apply`.

Add three lines to your configuration, run `terraform init` once, and keep using Terraform as you do now:

```hcl
terraform {
  required_providers {
    preflight = { source = "badmintoncryer/preflight" }
  }
}

data "preflight_check" "this" {}
```

```console
$ terraform apply
...
Plan: 2 to add, 0 to change, 0 to destroy.

Error: aws_lb_target_group.app: health_check.timeout 20 is not smaller than health_check.interval 10

main.tf line 30:
    30: timeout  = 20

Fix: Keep the timeout strictly below the interval
Rule: pf-elbv2-hc-timeout-interval
```

`terraform plan` accepts that target group. AWS rejects it in the middle of the apply, when other resources are already created.
tf-preflight knows about 2,900 such constraints and checks them right after the plan.

- **No new command.** Everyone who runs `terraform plan` or `terraform apply` on the configuration gets the check, CI included.
- **Nothing to set up.** No rules to write, no account, no extra AWS permissions.
- **Points at your code.** Findings name the Terraform attribute, the file and the line, also through modules, `for_each` and `dynamic`.
- **Backed by real deployments.** Rules come from [aws-preflight-rules](https://github.com/badmintoncryer/aws-preflight-rules),
  shared with [cdk-preflight](https://github.com/badmintoncryer/cdk-preflight). Nearly all carry the error AWS returned when the failing case was deployed.
- **Stays out of the provider's way.** Checks that your version of the AWS provider already does are skipped.

> **Status: no release yet.** Until the first one, build it with `cargo build --release`.

## Settings

```hcl
data "preflight_check" "this" {
  exclude = ["pf-elbv2-hc-timeout-interval"]   # skip a rule
  enforce = false                              # report as warnings, do not stop
}
```

New rules can stop a run after an upgrade. `terraform init` pins the version in `.terraform.lock.hcl`, so that happens only when you
upgrade on purpose.

How it works: the check runs your `terraform plan` a second time, without the state lock and without refreshing, and applies the rules
to the result. That adds 5 to 7 seconds. Things to know:

- A variable that you type at the prompt cannot be passed on. You get a warning that nothing was checked. Use `-var`, a `.tfvars` file or `TF_VAR_...`.
- With `-target`, Terraform leaves the check out, so nothing is checked.
- Destroy plans are not checked.
- On Windows with a local state file, nothing is checked yet: Terraform locks the file, so the second plan cannot read it. You get a warning.

## As a command

The same binary also works on its own, for CI without the provider or for a plan that you already have.

### Install

Download the archive for your platform from [Releases](https://github.com/badmintoncryer/tf-preflight/releases) and put
`tfpf` on your `PATH`. There are builds for Linux and macOS (x86_64, arm64) and Windows (x86_64). It needs
`terraform` on the `PATH` (tested with Terraform 1.17 and AWS provider 6.75), and nothing else.

### Use

Run it where you would run `terraform plan`. Everything after `--` goes to `terraform plan`.

```console
$ tfpf
$ tfpf -- -var-file=prod.tfvars -out=prod.tfplan
$ tfpf --plan prod.tfplan          # check a plan you already have
$ tfpf --format json               # for other tools
```

The exit code is 0 when nothing is wrong, 1 when there are errors, and 2 when the check could not run.
Without `-out`, the plan is kept in `.terraform/tf-preflight.tfplan`, so the `terraform apply` command that Terraform prints works as is.

### GitHub Actions

Findings show up as annotations on the lines of the pull request, and as a table on the run's summary page.

```yaml
- uses: hashicorp/setup-terraform@v3
- run: terraform init
- uses: badmintoncryer/tf-preflight@v0.1.0
```

It runs `terraform plan`, so give the job the credentials that plan needs. If an earlier step already saved a plan, pass it with
`plan: tfplan` and no plan is run. The other inputs are `working-directory`, `plan-args`, `exclude`, `enforce` and `version`;
see [action.yml](action.yml). The tag you pin is the version that runs.

### Settings file

New rules stop the run as soon as you upgrade. If you do not want that surprise in CI, pin the version.
`.tf-preflight.hcl`, next to your configuration:

```hcl
required_version = "0.1.0"                            # refuse to run with any other version
exclude          = ["pf-elbv2-hc-timeout-interval"]   # skip a rule
enforce          = false                              # report only, always exit 0
```

`--exclude <id,...>` and `--warn` do the same for one run.

## What it cannot see

- Values that are unknown until apply. JSON that contains the ARN of a resource you are creating is unknown as a whole,
  which is common for ECS container definitions and IAM policies. Those are listed as `not checked`.
- Rules that do not translate to Terraform yet. They are counted in the last line; `--skipped` lists them.
- Permissions, quotas, and names that are already taken. It never calls AWS.

## How it works

`terraform show -json` gives the planned values. `mapping/` says which Terraform attribute corresponds to which CloudFormation
property, so the shared rules, written against the CloudFormation shape, run unchanged on the engine that
[cloudformation-validate](https://github.com/aws-cloudformation/cloudformation-validate) provides. Findings are translated back.

```
src/                     the tool
data/data.json.gz        rules and mapping, embedded in the binary (generated)
mapping/auto.json        attribute mapping derived from the two schemas (generated)
mapping/overrides.yaml   what the generator cannot decide
mapping/usable.txt       rules that survive the round trip through the mapping (generated)
mapping/exceptions.yaml  corrections to that list, with reasons
mapping/provider.json    rules the AWS provider enforces itself, and since which version (generated)
scripts/                 what generates them
action.yml, action/      the GitHub Action
```

## Development

```console
$ cargo test                        # compares the output for tests/fixtures/*; UPDATE=1 rewrites it
$ tests/plan-fixtures.sh            # rebuilds the plans (needs terraform, not AWS)
```

`tests/fixtures/reject` holds 15 settings that we applied to a real account; AWS rejected all 15. `accept` holds the corrected
versions, which were all created.

To take in new rules or a new provider version, check out aws-preflight-rules next to this repository and run `npm run bundle` there, then:

```console
$ npm ci
$ mkdir -p .cache                   # see scripts/inputs.js for the two files that go here
$ npm run map && npm run gate       # which rules work on Terraform
$ node scripts/parity.js && cargo test parity -- --ignored   # the scripts and the tool convert alike
$ npm run provider -- <dir>         # which of them the provider already does; <dir> is an initialized configuration
$ npm run data && cargo test
```

Apache-2.0
