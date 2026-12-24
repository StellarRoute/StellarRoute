# Remove 0.0.0.0/0 egress from RDS and Redis security groups (#1776)

## Summary
The `rds` and `redis` security groups allowed all outbound traffic to
`0.0.0.0/0`. Data-tier instances never need to initiate internet connections,
so their egress rules are now restricted to the VPC CIDR. ALB and ECS groups
are unchanged.

## Changes
- `deploy/aws/terraform/security.tf`: replaced the all-egress blocks on
  `aws_security_group.rds` and `aws_security_group.redis` with a commented,
  VPC-scoped rule. ECS still reaches both through the existing ingress rules,
  so application connectivity is unaffected.

## Acceptance criteria
- [x] Only the two data-tier egress rules changed; ALB/ECS groups untouched.
- [x] PR explains why ECS still reaches both groups (ingress rules are unchanged).
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `terraform plan` — not run (Terraform/AWS credentials unavailable).

## Validation
Inspected the HCL and confirmed no `0.0.0.0/0` egress remains for those groups.

closes #1776
