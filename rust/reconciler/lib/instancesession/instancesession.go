// Package instancesession is what the primary, the core of a node and a
// workload share of the session of an instance that runs as a service
// account: the form of the token, the lifetime of a session and where a
// container finds the socket it asks on.
package instancesession

import (
	"crypto/sha256"
	"path/filepath"
	"strconv"
	"time"
)

const (
	// TokenKind starts the bearer token of a session:
	// "s_<id of the session>.<secret>".
	TokenKind = "s_"

	// Lifetime is how long a session is valid from its creation, on the
	// clock of the primary.
	Lifetime = 12 * time.Hour
	// RenewAfter is how long a container is told to wait before it asks for
	// the next session.
	RenewAfter = 6 * time.Hour

	// SocketEnv names the environment variable that holds the path of the
	// socket inside the container.
	SocketEnv = "OPENDEPLOY_SESSION_SOCK_PATH"
	// ContainerDir is where the directory of the socket is mounted in the
	// container, read-only.
	ContainerDir = "/run/opendeploy-session"
	// SocketName is the file name of the socket in that directory.
	SocketName = "session.sock"
	// RequestPath is the path of the one request the socket takes.
	RequestPath = "/v1/instance-session"
	// ContentType is the content type of the request and of the reply:
	// InstanceSessionRequest and InstanceSessionReply, encoded as the
	// bodies of the API are.
	ContentType = "application/x-protobuf"
)

// HostDir is the directory of an instance on its node, under the root of the
// session directories: it holds the socket, and the container mounts it.
func HostDir(root string, instanceID uint64) string {
	return filepath.Join(root, strconv.FormatUint(instanceID, 10))
}

// SecretHash is what a session holds of the secret of its token.
func SecretHash(secret string) []byte {
	sum := sha256.Sum256([]byte(secret))
	return sum[:]
}

// Token is the bearer token of the session with the id, for the secret
// whose hash the session holds.
func Token(sessionID uint64, secret string) string {
	return TokenKind + strconv.FormatUint(sessionID, 10) + "." + secret
}
