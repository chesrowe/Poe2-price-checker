# GitHub fixtures

`releases.json`: the answer to `GET /repos/chesrowe/Poe2-price-checker/releases`,
cut down to the fields the app reads. Hand-written; the v0.1.14 and v0.1.16
notes are copied (shortened) from the real releases. `mock_sites.py` serves
it for the harness's `updated` step.

`mrw-exceptional.json`: one of MrW Overlay's published exceptional-base scan
files (`exceptional-<shard>.json.gz` on the `data` release of
`kadircelebi/poe2-filtre-data`), in their `trade.Share` format. Hand-written
from their source (`internal/trade/scanner.go`, `internal/prices/snapshot.go`);
`SCANNED_AT` is replaced with the time `mock_sites.py` started, and the file
gzipped, when it serves it (with a release listing naming it).
