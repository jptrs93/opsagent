package main

import "strings"

// The restore of a primary reads a local copy of its backup path, and the
// installer reaches no bucket. An operator makes the copy with any S3 tool.
// The harness has none in a VM, so it makes the copy with this script: a
// listing and a GET of each object, signed with SigV4, and the Python a node
// VM already holds.

const blockCopyScript = `
import datetime, hashlib, hmac, os, sys, urllib.parse, urllib.request
import xml.etree.ElementTree as ET

endpoint, region, bucket, prefix, dest = sys.argv[1:6]
access, secret = os.environ["AWS_ACCESS_KEY_ID"], os.environ["AWS_SECRET_ACCESS_KEY"]
host = urllib.parse.urlsplit(endpoint).netloc
EMPTY = hashlib.sha256(b"").hexdigest()

def sign(key, msg):
    return hmac.new(key, msg.encode(), hashlib.sha256).digest()

def get(path, query):
    now = datetime.datetime.now(datetime.timezone.utc)
    stamp, day = now.strftime("%Y%m%dT%H%M%SZ"), now.strftime("%Y%m%d")
    path = urllib.parse.quote(path, safe="/-_.~")
    qs = "&".join(urllib.parse.quote(k, safe="-_.~") + "=" + urllib.parse.quote(v, safe="-_.~") for k, v in sorted(query.items()))
    headers = "host:%s\nx-amz-content-sha256:%s\nx-amz-date:%s\n" % (host, EMPTY, stamp)
    signed = "host;x-amz-content-sha256;x-amz-date"
    request = "\n".join(["GET", path, qs, headers, signed, EMPTY])
    scope = "%s/%s/s3/aws4_request" % (day, region)
    to_sign = "\n".join(["AWS4-HMAC-SHA256", stamp, scope, hashlib.sha256(request.encode()).hexdigest()])
    key = sign(sign(sign(sign(("AWS4" + secret).encode(), day), region), "s3"), "aws4_request")
    auth = "AWS4-HMAC-SHA256 Credential=%s/%s, SignedHeaders=%s, Signature=%s" % (access, scope, signed, hmac.new(key, to_sign.encode(), hashlib.sha256).hexdigest())
    req = urllib.request.Request(endpoint + path + ("?" + qs if qs else ""), headers={"x-amz-date": stamp, "x-amz-content-sha256": EMPTY, "Authorization": auth})
    return urllib.request.urlopen(req, timeout=60).read()

prefix = prefix.strip("/") + "/"
keys, token = [], None
while True:
    query = {"list-type": "2", "prefix": prefix}
    if token:
        query["continuation-token"] = token
    page = ET.fromstring(get("/" + bucket, query))
    tag = lambda name: "{http://s3.amazonaws.com/doc/2006-03-01/}" + name
    keys += [c.findtext(tag("Key")) for c in page.iter(tag("Contents"))]
    if page.findtext(tag("IsTruncated")) != "true":
        break
    token = page.findtext(tag("NextContinuationToken"))

copied = 0
for key in keys:
    rel = key[len(prefix):]
    if not rel.startswith("physical-v1/") or any(p in ("", ".", "..") for p in rel.split("/")):
        continue
    target = os.path.join(dest, rel)
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with open(target, "wb") as f:
        f.write(get("/" + bucket + "/" + key, {}))
    copied += 1
    print("copied", rel)
if not copied:
    sys.exit("the backup path holds no block file: " + ", ".join(keys))
`

// copyBackupBlocks copies the directory of each storage format under the
// backup path of the bucket to dest on a VM.
func (c *config) copyBackupBlocks(name string, state map[string]string, dest string) error {
	script := strings.Join([]string{
		"set -euo pipefail",
		"cat >/tmp/opd-block-copy.py <<'PYEOF'" + blockCopyScript + "PYEOF",
		"rm -rf " + shellQuote(dest),
		"AWS_ACCESS_KEY_ID=" + shellQuote(state["OPD_RESTORE_S3_ACCESS_KEY_ID"]) +
			" AWS_SECRET_ACCESS_KEY=" + shellQuote(state["OPD_RESTORE_S3_SECRET_ACCESS_KEY"]) +
			" python3 -I /tmp/opd-block-copy.py " + strings.Join([]string{
			shellQuote(strings.TrimRight(state["OPD_RESTORE_S3_ENDPOINT"], "/")), shellQuote(state["OPD_RESTORE_S3_REGION"]),
			shellQuote(state["OPD_RESTORE_S3_BUCKET"]), shellQuote(state["OPD_RESTORE_S3_PATH"]), shellQuote(dest)}, " "),
	}, "\n")
	return c.vmBash(name, script)
}
