package nixdocker

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/preparerlog"
)

const testCommit = "0123456789ABCDEF0123456789ABCDEF01234567"

func TestCheckedOutFlakePathRequiresLocalFile(t *testing.T) {
	repoDir := t.TempDir()
	flakePath := filepath.Join(repoDir, "nix", "app", "flake.nix")
	if err := os.MkdirAll(filepath.Dir(flakePath), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(flakePath, []byte("{}"), 0o644); err != nil {
		t.Fatal(err)
	}

	got, err := checkedOutFlakePath(repoDir, "nix/app/flake.nix")
	if err != nil {
		t.Fatal(err)
	}
	if got != flakePath {
		t.Fatalf("path = %q, want %q", got, flakePath)
	}
}

func TestCheckedOutFlakePathRejectsEscapingPath(t *testing.T) {
	if _, err := checkedOutFlakePath(t.TempDir(), "../flake.nix"); err == nil {
		t.Fatal("expected escaping path error")
	}
}

func TestCheckedOutFlakePathRejectsMissingFile(t *testing.T) {
	if _, err := checkedOutFlakePath(t.TempDir(), "flake.nix"); err == nil {
		t.Fatal("expected missing file error")
	}
}

func TestCheckedOutFlakePathRejectsNonRegularAndWrongBasename(t *testing.T) {
	repoDir := t.TempDir()
	if err := os.WriteFile(filepath.Join(repoDir, "real.nix"), []byte("{}"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("real.nix", filepath.Join(repoDir, "flake.nix")); err != nil {
		t.Fatal(err)
	}
	if _, err := checkedOutFlakePath(repoDir, "flake.nix"); err == nil {
		t.Fatal("expected symlink rejection")
	}
	if _, err := checkedOutFlakePath(repoDir, "real.nix"); err == nil {
		t.Fatal("expected non-flake.nix basename rejection")
	}
}

func TestLineCaptureKeepsTailAndForwards(t *testing.T) {
	var forwarded strings.Builder
	capture := newLineCapture(&forwarded, 2)
	_, _ = capture.Write([]byte("one\ntwo\nthr"))
	_, _ = capture.Write([]byte("ee\n\n"))
	if forwarded.String() != "one\ntwo\nthree\n\n" {
		t.Fatalf("forwarded = %q", forwarded.String())
	}
	if got := capture.Lines(); !reflect.DeepEqual(got, []string{"three", ""}) {
		t.Fatalf("lines = %q", got)
	}
	if capture.LastNonEmpty() != "three" {
		t.Fatalf("last = %q", capture.LastNonEmpty())
	}
	_, _ = capture.Write([]byte("/nix/store/abc-image.json"))
	if capture.LastNonEmpty() != "/nix/store/abc-image.json" {
		t.Fatalf("unterminated last line = %q", capture.LastNonEmpty())
	}
}

func TestNeedsCredentials(t *testing.T) {
	if !needsCredentials([]string{"warning: unable to download 'https://github.com/acme/private/archive/x.tar.gz': HTTP error 404", "error: ... HTTP error 401"}) {
		t.Fatal("401 must classify as a credential fetch")
	}
	if needsCredentials([]string{"error: builder for '/nix/store/x.drv' failed with exit code 1"}) {
		t.Fatal("build failures must not classify as credential fetches")
	}
}

func TestImageRefUsesBuildInputsAndCommit(t *testing.T) {
	nix := &apigen.NixImageBuild{
		Repo:   "github.com/acme/platform",
		Flake:  "services/api/flake.nix",
		Target: ".#apiImage",
	}
	ref := imageRef(nix, testCommit)
	if !strings.HasPrefix(ref, "opendeploy.local/nix-docker-build/v2/") {
		t.Fatalf("image ref = %q, want v2 cache namespace", ref)
	}
	if !strings.HasSuffix(ref, ":"+strings.ToLower(testCommit)) {
		t.Fatalf("image ref = %q, want lowercase commit tag", ref)
	}

	same := imageRef(&apigen.NixImageBuild{
		Repo:   nix.Repo,
		Flake:  nix.Flake,
		Target: nix.Target,
	}, strings.ToLower(testCommit))
	if same != ref {
		t.Fatalf("equivalent build ref = %q, want %q", same, ref)
	}

	changes := []*apigen.NixImageBuild{
		{Repo: "github.com/acme/other", Flake: nix.Flake, Target: nix.Target},
		{Repo: nix.Repo, Flake: "services/secondary/flake.nix", Target: nix.Target},
		{Repo: nix.Repo, Flake: nix.Flake, Target: ".#workerImage"},
	}
	for _, changed := range changes {
		if got := imageRef(changed, testCommit); got == ref {
			t.Errorf("changed build inputs reused image ref %q", got)
		}
	}
	if imageSourceKey(nix, "linux", "amd64") == imageSourceKey(nix, "linux", "arm64") {
		t.Fatal("platform change did not change image source key")
	}
}

func TestPrepareReusesReadyImageBeforeCheckout(t *testing.T) {
	dep := testNixDeployment()
	log, _, err := preparerlog.New(context.Background(), dep)
	if err != nil {
		t.Fatal(err)
	}
	defer log.Close()

	p := New(nil)
	var checkedRef string
	p.imageReady = func(_ context.Context, ref string) error {
		checkedRef = ref
		return nil
	}
	artifact, status := p.Prepare(context.Background(), dep, log)
	wantRef := imageRef(dep.Deployment.Spec.Container().Source.Value.NixImageBuild, dep.WorkloadVersion())
	if status != apigen.ImageStatus_IMAGE_STATUS_READY {
		t.Fatalf("status = %v, want READY", status)
	}
	if artifact != wantRef || checkedRef != wantRef {
		t.Fatalf("artifact/checked ref = %q/%q, want %q", artifact, checkedRef, wantRef)
	}
}

func TestPrepareFailsOnContainerdCacheCheckError(t *testing.T) {
	dep := testNixDeployment()
	log, _, err := preparerlog.New(context.Background(), dep)
	if err != nil {
		t.Fatal(err)
	}
	defer log.Close()

	p := New(nil)
	p.imageReady = func(context.Context, string) error { return errors.New("containerd unavailable") }
	artifact, status := p.Prepare(context.Background(), dep, log)
	if status != apigen.ImageStatus_IMAGE_STATUS_FAILED || artifact != "" {
		t.Fatalf("artifact/status = %q/%v, want empty/FAILED", artifact, status)
	}
}

func testNixDeployment() *apigen.DeploymentRecord {
	return &apigen.DeploymentRecord{
		Deployment: apigen.Deployment{ID: 987654, Spec: apigen.DeploymentSpec{Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{Source: apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{NixImageBuild: &apigen.NixImageBuild{Repo: "github.com/acme/platform", Flake: "services/api/flake.nix", Target: ".#apiImage"}}}, Version: testCommit}}}}},
		Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 3}},
	}
}

func TestFormatImageSize(t *testing.T) {
	tests := map[int64]string{
		0:                  "0 B",
		1023:               "1023 B",
		1024:               "1.0 KiB",
		5 * 1024 * 1024:    "5.0 MiB",
		1536 * 1024 * 1024: "1.5 GiB",
	}
	for size, want := range tests {
		if got := formatImageSize(size); got != want {
			t.Errorf("formatImageSize(%d) = %q, want %q", size, got, want)
		}
	}
}
