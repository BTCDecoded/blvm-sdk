# nested-counts-maintainers-from-approved-teams

Status: current
Symbols: `NestedMultisig::verify`; `maintainers_approved`; `teams_approved`; `team_approved`

## Choice

`maintainers_approved` sums valid unique maintainers only from teams that met `maintainers_per_team_required`. A team that fell short contributes zero to that total.

## Because

After counting unique valid signatures for a team, `verify` sets `team_approved` when `valid_sigs >= maintainers_per_team_required`. Only then does it increment `teams_approved` and add `valid_sigs` to `total_maintainers_approved`. `team_details` still records the short team's `maintainers_signed`. `inter_team_approved` uses `teams_approved`, not the raw maintainer sum. `maintainers_required` is `teams_required * maintainers_per_team_required`. A later agent that added every team's `valid_sigs` into `maintainers_approved` would report a higher total than the nested rule, and a caller that compared that total to `maintainers_required` could treat a failed nested vote as passed. The crate docs do not describe this nested result.

## Rejected

Summing every unique valid maintainer across all teams into `maintainers_approved`. Approving the nested vote when the raw maintainer sum meets `maintainers_required` even if too few teams passed. Dropping `team_details` for teams that fell short.

## Falsify

`maintainers_approved` includes `valid_sigs` from a team whose `approved` flag is false, or `inter_team_approved` is true while `teams_approved < teams_required`.

## Anchors

`NestedMultisig::verify` and `NestedMultisigResult` in `src/governance/nested_multisig.rs`. `TeamApprovalStatus.maintainers_signed` still reports the short team's count.

`teams_approved` counts teams, not maintainers.
