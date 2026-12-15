# Performance exceptions

A pull request that makes a gated metric more than 5% worse than the baseline
merges only with an entry here and the owner's approval of that pull request
(spec R-042). CI checks both: the entry must name the pull request as `#<number>`
in the same pull request. The ceilings of the spec's budget table stay mandatory;
no entry can waive them.

| Date | Pull request | Metric | Baseline | Candidate | Change | Rationale |
| --- | --- | --- | --- | --- | --- | --- |
