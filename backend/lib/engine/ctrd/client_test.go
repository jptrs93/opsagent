package ctrd

import (
	"context"
	"errors"
	"testing"

	"github.com/containerd/containerd/api/services/tasks/v1"
	"github.com/containerd/containerd/api/types/task"
	containerd "github.com/containerd/containerd/v2/client"
	"github.com/containerd/containerd/v2/core/containers"
	"github.com/containerd/containerd/v2/pkg/oci"
	"github.com/containerd/errdefs"
	"github.com/opencontainers/runtime-spec/specs-go"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/types/known/anypb"
)

type lookupStore struct {
	containers.Store
	err error
}

func (s lookupStore) Get(_ context.Context, id string) (containers.Container, error) {
	return containers.Container{ID: id, Spec: &anypb.Any{Value: []byte("{}")}}, s.err
}

type lookupTasks struct {
	tasks.TasksClient
	loadErr, statusErr error
	status             task.Status
	loaded             bool
}

func (s *lookupTasks) Get(_ context.Context, req *tasks.GetRequest, _ ...grpc.CallOption) (*tasks.GetResponse, error) {
	// The client asks once for the task handle and again for its status.
	err := s.statusErr
	if !s.loaded {
		s.loaded = true
		err = s.loadErr
	}
	return &tasks.GetResponse{Process: &task.Process{ID: req.ContainerID, Status: s.status}}, err
}

func TestLoadTaskDistinguishesMissingFromUnknown(t *testing.T) {
	missing := status.Error(codes.NotFound, "gone")
	timeout := status.Error(codes.DeadlineExceeded, "timed out")
	for _, tc := range []struct {
		name                             string
		containerErr, loadErr, statusErr error
		status                           task.Status
		wantErr                          error
	}{
		{name: "container gone", containerErr: errdefs.ErrNotFound, wantErr: ErrNotFound},
		{name: "container lookup timeout", containerErr: context.DeadlineExceeded, wantErr: context.DeadlineExceeded},
		{name: "task gone", loadErr: missing, wantErr: ErrNotFound},
		{name: "task lookup timeout", loadErr: timeout, wantErr: context.DeadlineExceeded},
		{name: "gone during status check", statusErr: missing, wantErr: ErrNotFound},
		{name: "status timeout", statusErr: timeout, wantErr: context.DeadlineExceeded},
		{name: "never started", status: task.Status_CREATED, wantErr: ErrNotFound},
		{name: "exited", status: task.Status_STOPPED, wantErr: ErrNotFound},
		{name: "running", status: task.Status_RUNNING},
		{name: "paused", status: task.Status_PAUSED},
		{name: "pausing", status: task.Status_PAUSING},
		{name: "unknown", status: task.Status_UNKNOWN},
	} {
		t.Run(tc.name, func(t *testing.T) {
			cl, err := containerd.New("", containerd.WithServices(
				containerd.WithContainerStore(lookupStore{err: tc.containerErr}),
				containerd.WithTaskClient(&lookupTasks{loadErr: tc.loadErr, statusErr: tc.statusErr, status: tc.status}),
			))
			if err != nil {
				t.Fatal(err)
			}
			defer cl.Close()
			client := &Client{c: cl}
			got, err := client.LoadTask(t.Context(), "example")
			if tc.status == task.Status_UNKNOWN && tc.wantErr == nil {
				if err == nil || errors.Is(err, ErrNotFound) {
					t.Fatalf("unknown status gave %v, want a retryable error", err)
				}
				return
			}
			if !errors.Is(err, tc.wantErr) || (got != nil) != (tc.wantErr == nil) {
				t.Fatalf("LoadTask returned %v, %v, want error %v", got, err, tc.wantErr)
			}
		})
	}
}

func TestVersionAtLeast(t *testing.T) {
	cases := []struct {
		version string
		want    bool
	}{
		{"v2.3.5", true},
		{"2.3.0", true},
		{"v2.4.0-beta.0", true},
		{"v3.0.0", true},
		{"v2.2.8", false},
		{"v2.0.5", false},
		{"v1.7.35", false},
		{"", false},
		{"garbage", false},
		{"v2.3.5+unknown", true},
	}
	for _, tc := range cases {
		if got := versionAtLeast(tc.version, 2, 3); got != tc.want {
			t.Errorf("versionAtLeast(%q, 2, 3) = %v, want %v", tc.version, got, tc.want)
		}
	}
}

func TestProcessUserReadsTheResolvedIDs(t *testing.T) {
	uid, gid, err := processUser(&oci.Spec{Process: &specs.Process{User: specs.User{UID: 1000, GID: 2000, Username: "ignored"}}})
	if err != nil || uid != 1000 || gid != 2000 {
		t.Fatalf("processUser = %d:%d, %v, want 1000:2000", uid, gid, err)
	}
	if _, _, err := processUser(&oci.Spec{}); err == nil {
		t.Fatal("a spec with no process must be an error, not root")
	}
	if _, _, err := processUser(nil); err == nil {
		t.Fatal("a missing spec must be an error, not root")
	}
}
