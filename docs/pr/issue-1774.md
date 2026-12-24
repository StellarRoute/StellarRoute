# Enable RDS storage encryption (#1774)

## Summary
`aws_db_instance` never set `storage_encrypted`, so the AWS default
(unencrypted) applied to swap and audit data at rest. Storage encryption is now
explicitly enabled, with an optional KMS key variable.

## Changes
- `deploy/aws/terraform/data.tf`: `storage_encrypted = true` on the RDS
  instance.
- `deploy/aws/terraform/variables.tf`: added an optional `kms_key_id` variable.

## Migration note
Enabling encryption on an existing instance forces replacement. To preserve
data, take a snapshot, copy it with encryption enabled, and restore the new
encrypted instance from the copied snapshot before switching traffic.

## Acceptance criteria
- [x] Terraform declares `storage_encrypted = true`.
- [x] PR includes the snapshot-copy migration note.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `terraform validate` / `plan` — not run here (Terraform unavailable).

## Validation
Confirmed the HCL attribute is present and syntactically well-formed.

closes #1774
