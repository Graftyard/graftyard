# oraclebed's Terraform configuration (`run.sh`): three resources an integrations/github user manages on an existing
# GHES repository, each with its read back on the next plan.
terraform {
  required_providers {
    github = {
      source  = "integrations/github"
      version = "6.13.0"
    }
  }
}

variable "base_url" {}
variable "owner" {}
variable "repo" {}

provider "github" {
  base_url = var.base_url
  owner    = var.owner
}

resource "github_issue_label" "oracle" {
  repository  = var.repo
  name        = "terraform"
  color       = "5319e7"
  description = "made by oraclebed"
}

resource "github_issue" "oracle" {
  repository = var.repo
  title      = "terraform issue"
  body       = "made by oraclebed"
  labels     = [github_issue_label.oracle.name]
}

resource "github_repository_file" "oracle" {
  repository          = var.repo
  branch              = "main"
  file                = "terraform.txt"
  content             = "made by oraclebed\n"
  commit_message      = "oraclebed: terraform file"
  overwrite_on_create = true
}
