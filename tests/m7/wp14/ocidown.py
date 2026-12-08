#!/usr/bin/env python3
"""ocidown.py INSTALL OWNER [--dry-run]: BF-86's registry row's teardown of its blobs. Lists every object under
`oci/<OWNER>/` (`design/SHARED.md`, "Container registry": blob records, data, upload state, tails and journals) in
each of the install's site buckets, aborts any multipart upload left open under it, deletes the objects through R2's S3
API, and lists again; exits 1 unless every bucket then holds none. Only that owner's prefix is touched. Prints counts
per bucket, never a key's secret or a token.

Run with `uv run -q --with boto3 python3 tests/m7/wp14/ocidown.py graft-m4a 7880001`. Needs CLOUDFLARE_ACCOUNT_ID and
CLOUDFLARE_API_TOKEN (R2 write; its S3 credentials are the token's id and the SHA-256 of its value, as
`tests/fanout/purge.py` derives them), from the environment, never argv.
"""
import hashlib, json, os, sys, urllib.request

import boto3

install, owner = sys.argv[1], int(sys.argv[2])
dry = "--dry-run" in sys.argv
acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
prefix = f"oci/{owner}/"
v = json.load(urllib.request.urlopen(urllib.request.Request(
    f"https://api.cloudflare.com/client/v4/accounts/{acct}/tokens/verify", headers={"authorization": f"Bearer {tok}"}), timeout=30))
s3 = boto3.client("s3", endpoint_url=f"https://{acct}.r2.cloudflarestorage.com", region_name="auto",
                  aws_access_key_id=v["result"]["id"], aws_secret_access_key=hashlib.sha256(tok.encode()).hexdigest())
buckets = sorted(b["Name"] for b in s3.list_buckets()["Buckets"]
                 if b["Name"] in {f"{install}-site-{c}-packs" for c in "abcdefghijklmnopqrstuvwxyz"})
if not buckets:
    sys.exit(f"no site buckets for {install}")


def keys(b):
    out, tok_ = [], None
    while True:
        kw = {"Bucket": b, "Prefix": prefix, **({"ContinuationToken": tok_} if tok_ else {})}
        r = s3.list_objects_v2(**kw)
        out += [(o["Key"], o["Size"]) for o in r.get("Contents", [])]
        if not r.get("IsTruncated"):
            return out
        tok_ = r["NextContinuationToken"]


left = 0
for b in buckets:
    before = keys(b)
    ups = s3.list_multipart_uploads(Bucket=b, Prefix=prefix).get("Uploads", [])
    if not dry:
        for u in ups:
            s3.abort_multipart_upload(Bucket=b, Key=u["Key"], UploadId=u["UploadId"])
        for i in range(0, len(before), 1000):
            s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k, _ in before[i:i + 1000]], "Quiet": True})
    after = keys(b)
    left += len(after)
    print(f"{b}: {len(before)} objects ({sum(s for _, s in before) / 1e6:.1f} MB), {len(ups)} open uploads"
          f"{' (dry run)' if dry else ''} -> {len(after)} left")
sys.exit(1 if left and not dry else 0)
