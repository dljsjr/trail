# Source of these fixtures

Files under `input/` and `output/` are copied unchanged from
<https://github.com/cyberphone/json-canonicalization>, directory `testdata/`,
commit `32a48195b9b20fe67b1795e39e4509f14d860b45` (the head of `master` on
2026-11-28), fetched with:

    gh api repos/cyberphone/json-canonicalization/contents/testdata/<dir>/<file> \
        -H "Accept: application/vnd.github.raw"

`input/X.json` is a JSON text. `output/X.json` is its canonical form (RFC 8785).
The repository is the reference of RFC 8785, appendix I.
