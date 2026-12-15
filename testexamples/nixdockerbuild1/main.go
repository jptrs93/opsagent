package main

import (
	"fmt"
	"io"
	"io/fs"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/jptrs93/goutil/logu"
)

func main() {
	slog.SetDefault(logu.NewJSONLogger(os.Stdout, slog.LevelInfo))
	logf("nixdockerbuild1 env OPENDEPLOY_E2E_MESSAGE=%s", os.Getenv("OPENDEPLOY_E2E_MESSAGE"))
	logf("nixdockerbuild1 env OPENDEPLOY_E2E_COLOR=%s", os.Getenv("OPENDEPLOY_E2E_COLOR"))
	logf("nixdockerbuild1 env OPENDEPLOY_E2E_CONFIG=%s", os.Getenv("OPENDEPLOY_E2E_CONFIG"))
	logf("nixdockerbuild1 env OPENDEPLOY_E2E_SECRET=%s", os.Getenv("OPENDEPLOY_E2E_SECRET"))
	printAssetMount("/tmp")
	checkIPv4Egress()
	go probeInternalURL()

	for count := 1; ; count++ {
		logf("nixdockerbuild1 count=%d time=%s", count, time.Now().Format(time.RFC3339))
		time.Sleep(10 * time.Second)
	}
}

func checkIPv4Egress() {
	url := os.Getenv("OPENDEPLOY_E2E_IPV4_EGRESS_URL")
	if url == "" {
		return
	}

	client := &http.Client{Timeout: 10 * time.Second}
	response, err := client.Get(url)
	if err != nil {
		logf("nixdockerbuild1 ipv4 egress error=%v", err)
		return
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		logf("nixdockerbuild1 ipv4 egress error=%v", err)
		return
	}
	logf("nixdockerbuild1 ipv4 egress observed source=%s status=%d", strings.TrimSpace(string(body)), response.StatusCode)
}

func probeInternalURL() {
	url := os.Getenv("OPENDEPLOY_E2E_PROBE_URL")
	if url == "" {
		return
	}
	client := &http.Client{
		Timeout:   3 * time.Second,
		Transport: &http.Transport{DisableKeepAlives: true},
	}
	for {
		response, err := client.Get(url)
		if err != nil {
			logf("nixdockerbuild1 probe url=%s result=error err=%v", url, err)
		} else {
			body, _ := io.ReadAll(response.Body)
			response.Body.Close()
			logf("nixdockerbuild1 probe url=%s result=ok status=%d bytes=%d", url, response.StatusCode, len(body))
		}
		time.Sleep(5 * time.Second)
	}
}

func printAssetMount(root string) {
	info, err := os.Stat(root)
	if err != nil {
		logf("nixdockerbuild1 asset root %s error=%v", root, err)
		return
	}
	if !info.IsDir() {
		logf("nixdockerbuild1 asset root %s is not a directory", root)
		return
	}

	err = filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			logf("nixdockerbuild1 asset walk %s error=%v", path, err)
			return nil
		}
		if d.IsDir() {
			return nil
		}
		rel, relErr := filepath.Rel(root, path)
		if relErr != nil {
			rel = path
		}
		logf("nixdockerbuild1 asset file %s", rel)
		content, readErr := os.ReadFile(path)
		if readErr != nil {
			logf("nixdockerbuild1 asset read %s error=%v", rel, readErr)
			return nil
		}
		logf("nixdockerbuild1 asset content %s=%s", rel, strings.TrimSpace(string(content)))
		return nil
	})
	if err != nil {
		logf("nixdockerbuild1 asset walk root error=%v", err)
	}
}

func logf(format string, args ...any) {
	slog.Info(fmt.Sprintf(format, args...))
}

func fatalf(format string, args ...any) {
	slog.Error(fmt.Sprintf(format, args...))
	os.Exit(1)
}
