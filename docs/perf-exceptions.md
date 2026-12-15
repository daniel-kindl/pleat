# Performance exceptions

A pull request that makes a gated metric more than 5% worse than the baseline
merges only with an entry here and the owner's approval (spec R-042). CI checks
both:

- The pull request adds a row below whose "Pull request" cell is `#<number>`
  and whose Rationale is not empty.
- The owner approved the current head commit: an approving review of that
  commit, or, only when the owner authored the pull request, a comment with a line
  that is exactly `perf-exception approved <head-sha>`. Then re-run the failed CI job.

A new push needs a new approval. The ceilings of the spec's budget table stay mandatory;
no entry can waive them.

| Date | Pull request | Metric | Baseline | Candidate | Change | Rationale |
| --- | --- | --- | --- | --- | --- | --- |
