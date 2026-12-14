"""A read-only, loopback OCI registry for the real loadgen container in the VM."""

import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import platform
import tarfile


files = {}


def add(kind, content):
    digest = "sha256:" + hashlib.sha256(content).hexdigest()
    media = "application/vnd.oci.image." + kind
    path = "manifests" if kind == "manifest.v1+json" else "blobs"
    files[f"/v2/loadgen/{path}/{digest}"] = (media, digest, content)
    return {"mediaType": media, "digest": digest, "size": len(content)}


def prepare(binary):
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w") as tar:
        tar.add(binary, "loadgen")
        tar.add(binary.with_name("session"), "session")
    layer = add("layer.v1.tar", data.getvalue())
    config = add("config.v1+json", json.dumps({
        "architecture": {"aarch64": "arm64", "x86_64": "amd64"}[platform.machine()],
        "os": "linux",
        "config": {"Entrypoint": ["/loadgen"]},
        "rootfs": {"type": "layers", "diff_ids": [layer["digest"]]},
    }).encode())
    manifest = add("manifest.v1+json", json.dumps({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": config,
        "layers": [layer],
    }).encode())
    base = "/v2/loadgen/manifests/"
    files[base + "1"] = files[base + manifest["digest"]]


class Registry(BaseHTTPRequestHandler):
    def do_GET(self):
        entry = files.get(self.path)
        if not entry:
            self.send_error(404)
            return
        media, digest, data = entry
        self.send_response(200)
        self.send_header("Content-Type", media)
        self.send_header("Docker-Content-Digest", digest)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if self.command == "GET":
            self.wfile.write(data)

    do_HEAD = do_GET


if __name__ == "__main__":
    prepare(Path(__file__).with_name("loadgen"))
    ThreadingHTTPServer(("127.0.0.1", 5000), Registry).serve_forever()
