<p align="center">
  <img src="https://raw.githubusercontent.com/badmintoncryer/terraform-provider-preflight/main/assets/logo.png" alt="tf-preflight" width="104" height="104">
</p>

<h1 align="center">tf-preflight</h1>

<p align="center">
  <strong>Catch settings AWS will reject at <code>terraform plan</code> time.</strong>
</p>

For AWS on Terraform: find out that AWS will reject a setting **before** the old resource is destroyed, and before the change is merged.

`terraform plan` does not know many of the limits that AWS enforces. The plan looks fine, the pull request is merged, and then
`terraform apply` fails halfway:

- **The old one is already gone.** When a change needs a replacement, Terraform destroys the old resource first by default. If AWS
  then rejects the new one, you are left with neither.
- **It is already on main.** Part of the change is applied, the rest is not, and the fix has to go through review again.

tf-preflight checks about 3,500 of these limits during `terraform plan` and stops there. It also compares about 3,300 attributes
with [the length, range and pattern that the AWS API takes](#limits-of-the-aws-api). It does not catch everything; see [what it cannot see](#what-it-cannot-see).

## Use

Add this to your root module and run `terraform init` once. Then keep using `terraform plan` and `terraform apply` as you do now:

```hcl
terraform {
  required_providers {
    preflight = { source = "badmintoncryer/preflight" }
  }
}

data "preflight_check" "this" {}
```

Terraform allows one `required_providers` block per module. If you already have one, add only the `preflight` line to it.

```console
$ terraform plan
...
Error: aws_lb_target_group.app would be destroyed first, and its replacement would then fail to create. You would be left without it until this is fixed.

aws_lb_target_group.app: health_check.timeout 20 is not smaller than
health_check.interval 10 ("Health check timeout '20' must be smaller than the
interval '10'")

main.tf line 18:
    18: timeout  = 20

Fix: Keep the timeout strictly below the interval
Rule: pf-elbv2-hc-timeout-interval
To skip it, put this on the line above:
    # tfpf:ignore pf-elbv2-hc-timeout-interval
```

- **No new command.** Everyone who runs Terraform on the configuration gets the check, CI included. `apply` stops as well, before it
  creates or destroys anything.
- **Nothing to set up.** No rules to write, no account, no extra AWS permissions.
- **Points at your code.** Findings name the Terraform attribute, the file and the line, also through modules, `for_each` and `dynamic`.
- **Backed by real deployments.** Rules come from [aws-preflight-rules](https://github.com/badmintoncryer/aws-preflight-rules),
  shared with [cdk-preflight](https://github.com/badmintoncryer/cdk-preflight). Nearly all carry the error AWS returned when the failing case was deployed.
- **Stays out of the provider's way.** Checks that your version of the AWS provider already does are skipped.

> **Status: 0.x, so expect rough edges.** If a finding is wrong, [skip the rule](#skip-a-rule) and please
> [open an issue](https://github.com/badmintoncryer/terraform-provider-preflight/issues).

## Skip a rule

In one place, with a comment on the line, on the line above it, or above the resource to cover all of it. The rule id is required:

```hcl
# tfpf:ignore pf-elbv2-hc-timeout-interval  (say why here)
timeout = 20
```

Everywhere, or in a module that you cannot edit:

```hcl
data "preflight_check" "this" {
  exclude = ["pf-elbv2-hc-timeout-interval"]
  enforce = false   # only warn, never stop
}
```

New rules can stop a run after an upgrade. `terraform init` pins the version in `.terraform.lock.hcl`, so that happens only when you
upgrade on purpose.

## Limits of the AWS API

AWS publishes what its API takes. Where no rule looks at an attribute, tf-preflight compares the value with that:

```console
Error: aws_iam_role.app: description is "Role for the app — read only", which
does not match ^[\u0009\u000A\u000D\u0020-\u007E\u00A1-\u00FF]*$, because of '—'
```

| Rule | Finds | Effect |
|---|---|---|
| `tf-api-limit` | a value outside the length, range, number of items or pattern | stops the run. It only warns when we have not seen AWS take or turn down any value of that attribute, since the match between the two names is then a guess |
| `tf-api-value` | a value that is not in the list of the API | warns, because AWS may have added it since |

Both ids work in `tfpf:ignore` and `exclude`, like any other rule.

### Calls in Step Functions and EventBridge Scheduler

A state machine (`arn:aws:states:::aws-sdk:...` and integrations such as `ecs:runTask`) and a schedule with a universal target
(`arn:aws:scheduler:::aws-sdk:...`) carry their AWS calls as text. Those are compared with the API as well:

```console
Error: aws_scheduler_schedule.stop: rds stopDBCluster: has no parameter DBClusterIdentifier; EventBridge
Scheduler writes it DbClusterIdentifier. AWS turns the schedule down when it is created.
```

| Rule | Finds | Effect |
|---|---|---|
| `pf-api-call-invalid` | a missing parameter, a wrong type, a name in the wrong case, a call that the service cannot make | stops the run |
| | a value outside the length, range or pattern, or something missing deeper in the input. AWS creates the state machine or the schedule, and the call fails when it runs | warns |
| `pf-api-call-suspect` | a service, API, parameter or value that the API does not have | warns, because AWS may have added it since |

The provider also asks AWS about a state machine during the plan, but only when all of the definition is known, and not about a schedule.
Values that are not known yet are left alone: those of other resources, and those with `.$` or `{% %}`. So is a definition from
`templatefile()` with such values in it. One from `jsonencode()` or a heredoc is read around them.

## Good to know

The check runs your `terraform plan` a second time, without the state lock and without refreshing, and applies the rules to the result.

- **It takes time.** In our tests it added about 5 seconds, or 3 when nothing changes. On the machines of HCP Terraform it added about 25
  seconds. Data sources are read twice, so slow ones add more.
- **It never passes silently when it could not check.** The run stops with `Not checked:` and the reason. The usual one is a variable
  typed in at the prompt: use `-var`, a `.tfvars` file or `TF_VAR_<name>`. With `enforce = false` it is a warning.
- **`-target` leaves the check out.** Terraform skips the data source, so nothing is checked. Destroy plans and `terraform test` are not
  checked either.
- **Do not add `depends_on` to it.** Terraform would then put the check off until the apply, which is too late.

| Where | Status |
|---|---|
| Linux, macOS, Windows | Tested on every change, with Terraform |
| OpenTofu | Tested by hand with 1.13, from a local copy. Not in the OpenTofu registry yet, so `tofu init` does not find it |
| Atlantis | Not tested on a server. The commands that it runs by default work (`plan -input=false -refresh -out`, then `apply` of that file) |
| HCP Terraform, remote execution | Tested by hand on the real service with Terraform 1.17, started from the UI and from a push to GitHub: a rejected setting stops the plan and the apply does not run, a good one passes the plan, and an apply without AWS resources goes through |
| HCP Terraform, local execution (`cloud` block, only the state is in HCP Terraform) | Not tested on the real service. `plan` and `apply` stop as they should against a stand-in for its API |
| Terraform Enterprise | **Not tested** |

## As a command

The same binary also works on its own, for CI without the provider or for a plan that you already have.

### Install

Download the zip for your platform from [Releases](https://github.com/badmintoncryer/terraform-provider-preflight/releases), rename
the program in it to `tfpf`, and put that on your `PATH`:

```console
$ gh release download --repo badmintoncryer/terraform-provider-preflight --pattern '*_linux_amd64.zip'
$ unzip terraform-provider-preflight_*_linux_amd64.zip 'terraform-provider-preflight_v*'
$ mv terraform-provider-preflight_v* ~/.local/bin/tfpf
```

There are builds for Linux and macOS (amd64, arm64) and Windows (amd64). It needs
`terraform` on the `PATH` (tested with Terraform 1.17 and AWS provider 6.75), and nothing else.

Every file of a release is attested. To check that yours was built by this repository's release workflow:

```console
$ gh attestation verify terraform-provider-preflight_*_linux_amd64.zip --repo badmintoncryer/terraform-provider-preflight
```

The [action](#github-actions) does this on every run.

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
- uses: badmintoncryer/terraform-provider-preflight@v0.1.10
```

It runs `terraform plan`, so give the job the credentials that plan needs. If an earlier step already saved a plan, pass it with
`plan: tfplan` and no plan is run. The other inputs are `working-directory`, `plan-args`, `exclude`, `enforce` and `version`;
see [action.yml](action.yml). The tag or commit you pin is the version that runs.

### Settings file

`tfpf:ignore` comments work here too. New rules stop the run as soon as you upgrade. If you do not want that surprise in CI, pin the
version. `.tf-preflight.hcl`, next to your configuration:

```hcl
required_version = "0.1.10"                           # refuse to run with any other version
exclude          = ["pf-elbv2-hc-timeout-interval"]   # skip a rule
enforce          = false                              # report only, always exit 0
```

`--exclude <id,...>` and `--warn` do the same for one run.

## What it cannot see

- Values that are unknown until apply. In `jsonencode(...)` only the unknown parts are left out, and a rule that needs one of
  them says nothing. JSON from elsewhere that contains the ARN of a resource you are creating is unknown as a whole, which is
  common for IAM policies. Those are listed as `not checked`.
- Rules that do not translate to Terraform yet. They are counted in the last line; `--skipped` lists them.
- Permissions, quotas, and names that are already taken. It never calls AWS.
- A problem in something that already exists, when your change does not touch it. AWS took it once, so changing a tag on an old cluster is
  not stopped.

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
mapping/others.json      rules of that list that do not fit a resource that only makes the same thing as another (generated)
mapping/exceptions.yaml  corrections to that list, with reasons
mapping/api.json         which member of the AWS API an attribute becomes, for the limits
mapping/provider.json    rules the AWS provider enforces itself, and since which version (generated)
scripts/                 what generates them
action.yml, action/      the GitHub Action
```

## Development

```console
$ cargo test                        # compares the output for tests/fixtures/*; UPDATE=1 rewrites it
$ tests/plan-fixtures.sh            # rebuilds the plans (needs terraform, not AWS)
```

With `CARGO_PROFILE_RELEASE_LTO=off`, a release build after a change takes about 10 seconds instead of a minute. CI does the same.

`mapping/api.json` was made once, by matching the names in the provider's schema with the API calls in its source. Only what
`terraform validate` lets through is in it. A `?` marks the ones for which neither the provider's acceptance tests nor its documentation
nor a deployment of ours has a value. To add an attribute, add a line; `npm run data` checks that both sides exist. The limits themselves
come from `model/api` of the shared rules.

`tests/fixtures/reject` holds 15 settings that we applied to a real account; AWS rejected all 15. `accept` holds the corrected
versions, which were all created.

The [intake workflow](.github/workflows/intake.yml) takes in new shared rules every day. A rule gets in when its own templates still give
the right answer after a trip to Terraform and back, and when it does not stop any of about 100 examples of terraform-aws-modules. Rules that
do are listed in `mapping/held.yaml` until someone looks at them. The workflow never makes a release.

To do the same by hand, for a new provider version for example, check out aws-preflight-rules next to this repository and run `npm ci` there, then:

```console
$ npm ci
$ scripts/intake.sh                 # the provider version is the one in tests/fixtures/accept/.terraform.lock.hcl
$ node scripts/parity.js && cargo test --release parity -- --ignored   # the scripts and the tool convert alike
$ tests/corpus/plans.sh plans && cargo build --release && node scripts/corpus.js plans target/release/tfpf   # false positives
$ npm run data && UPDATE=1 cargo test   # read the diff of tests/fixtures: only counts and wording should change
$ node scripts/explain.js <rule id>   # why a rule works on Terraform or not
```

Apache-2.0
