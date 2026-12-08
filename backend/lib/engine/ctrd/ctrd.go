// Package ctrd isolates all containerd usage behind a small surface.
//
// Default is the process-wide handle used by image preparers and container
// runners. It dials containerd lazily, so opendeploy still starts on hosts where
// containerd is absent — only container deployments fail, with a clear error.
package ctrd

import (
	"errors"
	"io"
)

// ErrNotFound is returned by LoadTask when no running container/task exists for
// the given id (the caller should perform a fresh spawn).
var ErrNotFound = errors.New("container task not found")

// ErrImageUnavailable marks a missing or incomplete local image so the
// operator can prepare the same instance again.
var ErrImageUnavailable = errors.New("container image unavailable")

// ErrImagePull marks a failed registry pull of an image the agent needs.
var ErrImagePull = errors.New("image pull failed")

// Resources are the cgroup limits applied to a one-shot build container.
type Resources struct {
	MemoryBytes int64
	CPUs        int
	Pids        int64
}

// BuildResult is the terminal state of a build container.
type BuildResult struct {
	Code      uint32
	OOMKilled bool
}

// ErrDevice is a failure to give a container its devices.
var ErrDevice = errors.New("device injection failed")

// Mount is a single host bind mount into the container.
type Mount struct {
	Source   string
	Dest     string
	ReadOnly bool
}

const DefaultFileDescriptorLimit = 2048

// ContainerSpec describes a container to create and start. The default data
// volume (if any) is already resolved into Mounts by the caller.
type ContainerSpec struct {
	ID            string   // deterministic container id (one per run of a placement)
	Image         string   // resolved image ref to run (as stored by Pull)
	User          string   // OCI process.user (uid, uid:gid, or name); empty = image default
	Env           []string // KEY=VALUE entries
	Args          []string // argv override (entrypoint+cmd); empty = image default
	Cwd           string   // process cwd; empty = image default
	DevShmSizeKB  int64    // optional /dev/shm tmpfs size override in KiB
	FileDescLimit int64    // optional RLIMIT_NOFILE override; 0 uses DefaultFileDescriptorLimit
	Mounts        []Mount  // host bind mounts
	LogDir        string   // stdout/stderr deployment log directory
	LogVersion    int32    // top-level deployment version for stdout/stderr records
	LogRun        int32    // deployment run number for stdout/stderr records
	// Stamped into every wal record so the log data is self describing and
	// needs no directory or catalog context to attribute a line.
	LogDeployment int32
	LogNode       int32
	LogOrdinal    int32

	// NetnsPath joins the container to a pre-created network namespace (the
	// virtual network). Empty = host networking.
	NetnsPath string
	// ResolvConfPath is a generated resolv.conf to bind-mount read-only when
	// NetnsPath is set (points at the machine's netproxy DNS). Empty = the
	// host's resolv.conf.
	ResolvConfPath string

	// NoNetwork gives the container an empty private network namespace.
	NoNetwork bool
	// Resources are applied by RunBuild only.
	Resources *Resources
	// Cgroup is where the container stands and what its group is given.
	// RunBuild sets it for a build.
	Cgroup *Cgroup
	// CDIDevices are the CDI names of the devices the container is given.
	CDIDevices []string
	// DefaultSeccomp applies containerd's default seccomp profile.
	DefaultSeccomp bool

	BeforeStart func(uid, gid uint32) error
}

// ImageStream is an OCI/Docker image tar stream to import into containerd.
type ImageStream struct {
	Reader io.Reader
	Ref    string // image ref to create/update in containerd
}

// ExitStatus is the terminal result of a container task.
type ExitStatus struct {
	Code uint32
	Err  error
}
