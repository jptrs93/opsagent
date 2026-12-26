// Command session runs in the workload container. The host test receives
// the resulting credential and the seed of its signing key on a pipe, so it
// can sign as the instance and try the session after the instance ends.
package main

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/binary"
	"encoding/hex"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/instancesession"
)

func main() {
	path := os.Getenv(instancesession.SocketEnv)
	if path == "" {
		log.Fatal("missing service account socket")
	}
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		log.Fatal(err)
	}
	secret := hex.EncodeToString(raw)
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		log.Fatal(err)
	}
	// InstanceSessionRequest has two length-delimited fields of 32 bytes:
	// the SHA-256 of the secret and the public key that signs the writes.
	body := append([]byte{0x0a, 32}, instancesession.SecretHash(secret)...)
	body = append(append(body, 0x12, 32), public...)
	client := http.Client{Timeout: 30 * time.Second, Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", path)
	}}}
	reply, err := client.Post("http://session"+instancesession.RequestPath, instancesession.ContentType, bytes.NewReader(body))
	if err != nil {
		log.Fatal(err)
	}
	defer reply.Body.Close()
	data, err := io.ReadAll(reply.Body)
	if err != nil {
		log.Fatal(err)
	}
	// Field 1 is InstanceSessionGranted. Its first varint is session_id.
	// The workload needs only that ID to assemble the token.
	if len(data) < 5 || data[0] != 0x0a {
		log.Fatalf("instance refused (HTTP %d)", reply.StatusCode)
	}
	size, n := binary.Uvarint(data[1:])
	if n <= 0 || size < 2 || size != uint64(len(data)-n-1) || data[n+1] != 0x08 {
		log.Fatal("malformed session reply")
	}
	id, n := binary.Uvarint(data[n+2:])
	if n <= 0 || id == 0 {
		log.Fatal("missing session ID")
	}
	fmt.Println(instancesession.Token(id, secret), hex.EncodeToString(private.Seed()))
}
