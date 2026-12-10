# User stories: public-ready

Reviewed against the code on 2026-12-10.

One entry per goal a user reaches with `public-ready`, the Given/When/Then lines that confirm it, and the test that
proves each. Status: `built` (every line names a test that exists), `partial`, `planned`, `gap`.

## Index

| Id | Goal | Actor | Status |
| --- | --- | --- | --- |
| US-1 | learn what still blocks making a repo public | maintainer | built |
| US-2 | keep private names and addresses out of a public repo | maintainer | built |
| US-3 | publish the files without the old history | maintainer | built |
| US-4 | let an agent or a script read the result | AI agent | built |
| US-5 | find commits that name a machine | maintainer | built |

## US-1: learn what still blocks making a repo public

```yaml
schema: 1
id: US-1
actor: maintainer
goal: learn what still blocks making a repo public
why: so that the switch is made on evidence, not on memory
status: built
accept:
  - gwt: Given a repo with no licence, when `check` runs, then it exits 1 and the line names the check.
    test: a_failing_check_exits_1
  - gwt: Given a check that cannot run, when `check` runs, then its line says unknown, not ok.
    test: an_unported_check_is_unknown_and_never_passes
  - gwt: Given a fail and an unknown, when the verdict is made, then fail wins and unknown is never ready.
    test: the_verdict_is_fail_over_unknown_over_ready
proof:
  cmd: cargo test --locked
```

## US-2: keep private names and addresses out of a public repo

```yaml
schema: 1
id: US-2
actor: maintainer
goal: keep private names and addresses out of a public repo
why: so that publishing does not disclose a person, a client or a machine
status: built
accept:
  - gwt: Given a tracked file with a private folder or a home path, when `check` runs, then it fails with the line.
    test: private_folder_and_home_path_fail
  - gwt: Given a client name only in an old commit, when `check` runs, then it fails without repeating the name.
    test: a_client_name_only_in_an_old_commit_fails_and_is_not_repeated
  - gwt: Given a personal address in a file, when `check` runs, then it fails while a noreply address passes.
    test: personal_email_in_file_fails_but_noreply_passes
proof:
  cmd: cargo test --locked
```

## US-3: publish the files without the old history

```yaml
schema: 1
id: US-3
actor: maintainer
goal: publish the files without the old history
why: so that an old secret or name does not become public with the repo
status: built
accept:
  - gwt: Given a clean clone, when `fresh-history plan` runs, then it counts files and history and changes nothing.
    test: plan_counts_files_and_history_and_changes_nothing
  - gwt: Given a clean clone, when `fresh-history apply` runs, then the new repo has one commit with the same bytes.
    test: apply_copies_one_commit_and_verifies
  - gwt: Given a target that exists, when `fresh-history apply` runs, then it refuses.
    test: apply_refuses_an_existing_target
proof:
  cmd: cargo test --locked
```

## US-4: let an agent or a script read the result

```yaml
schema: 1
id: US-4
actor: AI agent
goal: let an agent or a script read the result
why: so that the report is not parsed from aligned text
status: built
accept:
  - gwt: Given a repo, when `check --json` runs, then one document lists every check with the same exit code.
    test: json_reports_every_check_with_the_same_exit_code
  - gwt: Given no context, when `agent-help` runs, then it names the report keys and exit codes.
    test: agent_help_names_the_report_keys
proof:
  cmd: cargo test --locked
```

## US-5: find commits that name a machine

```yaml
schema: 1
id: US-5
actor: maintainer
goal: find commits that name a machine
why: so that a host name does not become public in the author field
status: built
accept:
  - gwt: Given a commit whose identity names a host, when `identity-leak check` runs, then it is listed with a reason.
    test: leaking_identities_are_flagged_with_a_reason
  - gwt: Given a clone that sets its own user, when `identity-leak config` runs, then it is listed.
    test: config_lists_clones_with_a_local_user_section
proof:
  cmd: cargo test --locked
```

## Retired

None.
