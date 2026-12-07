package inproc

import (
	"bufio"
	"context"
	"fmt"
	"io"
	"net/http"
	"testing"
)

// A client reaches the handler over HTTP/2, and a request body and its
// response stream in both directions at once.
func TestAClientStreamsBothWaysToTheHandler(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	l := Listen()
	go Serve(ctx, l, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.ProtoMajor != 2 {
			t.Errorf("the request arrived as %s", r.Proto)
		}
		rc := http.NewResponseController(w)
		w.WriteHeader(http.StatusOK)
		rc.Flush()
		lines := bufio.NewScanner(r.Body)
		for lines.Scan() {
			fmt.Fprintf(w, "echo %s\n", lines.Text())
			rc.Flush()
		}
	}))
	out, in := io.Pipe()
	req, _ := http.NewRequestWithContext(ctx, http.MethodPost, URL+"/echo", out)
	resp, err := l.Client().Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	replies := bufio.NewScanner(resp.Body)
	for _, word := range []string{"one", "two", "three"} {
		fmt.Fprintln(in, word)
		if !replies.Scan() || replies.Text() != "echo "+word {
			t.Fatalf("after %q the handler answered %q (%v)", word, replies.Text(), replies.Err())
		}
	}
	in.Close()
	if replies.Scan() {
		t.Fatalf("after the request ended the handler sent %q", replies.Text())
	}
}
