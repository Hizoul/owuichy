# Third-party attribution supplements (pre-release)

The adjacent inventory covers the locked native app graph for x86_64 Linux.
It is accompanied by original evidence rather than treating every synthesized
license record as complete attribution. This directory is not a legal
certification or authorization to publish.

- `CXX-QT-0.10.0-ATTRIBUTIONS.txt` preserves the exact SPDX blocks from 655
  files in the six crates' Cargo.lock-checksum-matching published archives.
  Their upstream MIT text itself has copyright placeholders; the appendix
  preserves actual KDAB, CXX Authors and contributor lines without inventing
  year ranges or relabeling contributors as owners.
- `async-stream-0.3.6-LICENSE` is the complete original archived license:
  both Carl Lerche 2019 and David Tolnay 2018 MIT sections are retained.
- `codespan-reporting-0.11.1-LICENSE` is the exact pinned upstream original.
  There are two locked codespan-reporting versions, so no name-wide override
  substitutes the older text for the newer crate.
- `APACHE-SOURCE-ATTRIBUTIONS.txt` preserves original ryu/sync_wrapper source
  headers. Exact pinned upstream inventories contained no NOTICE-named files;
  that is bounded source evidence, not a legal conclusion.
- `linux-keyutils-0.2.5-README.md` preserves its published README. The original
  linked license files were absent from both the archive and exact upstream
  revision. Its generic selected MIT terms are labeled synthesized in the main
  inventory. Original owner/year attribution remains unresolved; no year or
  copyright owner has been guessed. This item remains a publication blocker.

`provenance.json` records exact versions/revisions/archive hashes and the
original supplement hashes. Clarifications in about.toml are SHA-256-pinned;
name-scoped overrides must be reviewed after upgrades. The notice generator
also preserves this project's own original MIT text. Native dynamic libraries
come from distribution packages; their licensing/source obligations are not
replaced by this Cargo inventory.
