# go-public

Makes a GitHub repo public, only after its checks pass, then turns on what protects it. Without `--apply` it changes
nothing on GitHub and says what it would do.

```bash
cargo install --locked --git https://github.com/evocaslab/public-ready evocaslab-go-public
go-public OWNER/REPO --clone ../some-repo            # the dry run
go-public OWNER/REPO --clone ../some-repo --apply    # makes the repo and its whole history public
```

The built-in check is `public-ready check {clone}` without any name list or scanner, so several checks stay `unknown`
and the repo is refused. Give `ready` your flags in a `--config` file (see [Config](#config)).

It needs `git`, `gh` (logged in as an admin of the repo) and, for the built-in check, `public-ready` on `PATH`.

## What it does, in this order

1. Checks every repo of the call: the clone is of that repo, complete, clean and at origin's default branch;
   `public-ready check` and your own checks pass; each required job exists; no self-hosted runner group serves it. All
   refusals are printed together, and one of them stops all the repos. What cannot be read is a refusal.
2. Removes the Actions variables you name, such as one that holds a self-hosted runner's label.
3. Reads origin again and makes the repo public only when nothing was pushed since the checks began.
4. Turns on secret scanning, push protection, private vulnerability reports, approval for outside contributors' workflow
   runs, and a ruleset for the default branch (no deletion, no force push, your required checks). Each is read back.
5. Runs your last steps and prints `done:`.

A repo that is public already gets what is missing, so a second run finishes a first one that failed. GitHub locks a
repo for a short time after the change; only that answer is waited for, 5 minutes in all.

Exit codes: 0 ready, or done with `--apply`; 1 refused or not finished (`refused:` lines say what and how to go on);
2 a wrong command line or config.

## Config

`--config FILE` names a TOML file. It is never read from the repo that goes public, and an unknown key is an error.

```toml
required_checks = ["gate"]                # pull request jobs that the ruleset requires; default none
ruleset = "main: gate required"           # its name; default "default branch protected"
admin_bypass = true                       # the repo's admins may bypass it; default true
drop_variables = ["RUNNER"]               # Actions variables removed before the switch
restart_runs = true                       # cancel and rerun runs that wait for a self-hosted runner; default false
runner_groups = true                      # false: do not read the organization's runner groups (needs an org admin)
fetch = ["refs/archive/*:refs/archive/*"] # more refs of origin to fetch before the checks
ready = ["public-ready", "check", "{clone}", "--private-names", "names.txt"] # the built-in check's command
again = "make publish"                    # the command that `then:` names; default this program's own

[[check]]                                 # must exit 0; its `fail`, `unknown` and `refused:` lines are shown
name = "legal"
run = ["./legal-check", "{slug}", "{clone}"]

[[after_switch]]                          # right after the switch; a failure never stops the protection
name = "record"
says = "write down that the repo is public"  # shown by the dry run
run = ["./record", "{slug}"]

[[after_all]]                             # last, when the repo is public, protected and passes every check
name = "announce"
run = ["./announce", "{slug}"]
```

Commands run without a shell, in the current folder. They see `GO_PUBLIC_APPLY` (`1` or `0`) and
`GO_PUBLIC_ALREADY_PUBLIC` (the repos of the call that GitHub already calls public).

Why it exists and what else there is: [WHY.md](https://github.com/evocaslab/public-ready/blob/main/WHY.md#go-public).
