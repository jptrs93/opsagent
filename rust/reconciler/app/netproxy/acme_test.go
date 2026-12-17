package netproxy

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/asn1"
	"io"
	"net"
	"os"
	"path/filepath"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/acmenode"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"github.com/jptrs93/opsagent/rust/reconciler/util/certu"
)

func goClientHello(t *testing.T, config *tls.Config) []byte {
	t.Helper()
	server, client := net.Pipe()
	defer server.Close()
	defer client.Close()
	done := make(chan struct{})
	go func() {
		defer close(done)
		_ = tls.Client(client, config).Handshake()
	}()
	preface, _, err := readTLSClientHello(server)
	if err != nil {
		t.Fatalf("readTLSClientHello: %v", err)
	}
	_ = server.Close()
	<-done
	return preface
}

func TestClientHelloOffersReadsTheProtocolList(t *testing.T) {
	cases := []struct {
		name   string
		protos []string
		want   bool
	}{
		{"the challenge protocol alone", []string{acmeTLSProtocol}, true},
		{"the challenge protocol among others", []string{"h2", acmeTLSProtocol}, true},
		{"other protocols", []string{"h2", "http/1.1"}, false},
		{"no protocol list", nil, false},
	}
	for _, c := range cases {
		hello := goClientHello(t, &tls.Config{ServerName: "app.test", InsecureSkipVerify: true, NextProtos: c.protos})
		if got := clientHelloOffers(hello, acmeTLSProtocol); got != c.want {
			t.Errorf("%s: clientHelloOffers = %v, want %v", c.name, got, c.want)
		}
	}
	if clientHelloOffers(clientHelloRecord("app.test"), acmeTLSProtocol) {
		t.Error("a hello with a server name alone offers the challenge protocol")
	}
	if clientHelloOffers([]byte{22, 3, 1, 0, 2, 1, 0}, acmeTLSProtocol) {
		t.Error("a truncated hello offers the challenge protocol")
	}
}

func TestBuildStateRoutesAChallengeByItsMethod(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	server := newHTTPSServer(ctx, newCertStore(filepath.Join(t.TempDir(), CertBundleFileName)), func() *httpsState { return nil }, nil)
	snapshot := &apigen.WorkerLocalNetState{Seq: 1, AcmeChallenges: []apigen.AcmeHttpChallenge{
		{Hostname: "old.test", Token: "t0", KeyAuthorization: "t0.k"},
		{Hostname: "http.test", Token: "t1", KeyAuthorization: "t1.k", Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01},
		{Hostname: "Alpn.Test", Token: "t2", KeyAuthorization: "t2.k", Method: apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01},
	}}
	state := server.buildState(snapshot)
	if len(state.challenges) != 2 || state.challenges["t0"] != "t0.k" || state.challenges["t1"] != "t1.k" {
		t.Fatalf("HTTP-01 answers = %v, want the answers with no method and with HTTP-01", state.challenges)
	}
	if len(state.alpn) != 1 || state.alpn["alpn.test"] == nil {
		t.Fatalf("TLS-ALPN-01 hostnames = %d, want alpn.test alone", len(state.alpn))
	}
	if ports := (&ingressState{https: state}).wantedTLSPorts(); len(ports) != 1 {
		t.Fatalf("ports = %v, want 443 for a node with a TLS-ALPN-01 answer and no route", ports)
	}
	if ports := (&ingressState{https: server.buildState(&apigen.WorkerLocalNetState{AcmeChallenges: snapshot.AcmeChallenges[:2]})}).wantedTLSPorts(); len(ports) != 0 {
		t.Fatalf("ports = %v, want none for HTTP-01 answers alone", ports)
	}

	state = server.buildState(snapshot)
	first := state.alpn["alpn.test"]
	if again := server.buildState(snapshot).alpn["alpn.test"]; again != first {
		t.Fatal("a snapshot with the same answer built a new certificate")
	}
	snapshot.AcmeChallenges[2].KeyAuthorization = "t3.k"
	if next := server.buildState(snapshot).alpn["alpn.test"]; next == first {
		t.Fatal("a new answer kept the certificate of the old one")
	}
	if left := server.buildState(&apigen.WorkerLocalNetState{}); left != nil || len(server.alpnCerts.certs) != 0 {
		t.Fatal("the certificate of an answer outlived the answer")
	}
}

func TestIngressAnswersATlsAlpnChallengeAndServesTheHostnameOtherwise(t *testing.T) {
	certPEM, keyPEM, err := certu.GenerateSelfSignedServerCertificate([]string{"app.test"})
	if err != nil {
		t.Fatal(err)
	}
	bundlePath := filepath.Join(t.TempDir(), CertBundleFileName)
	if err := WriteCertBundle(bundlePath, &apigen.CertBundle{Seq: 1, Certs: []apigen.CertBundleEntry{
		{CertID: "acme:app.test", Pem: append(append([]byte{}, certPEM...), keyPEM...)},
	}}); err != nil {
		t.Fatal(err)
	}
	certs := newCertStore(bundlePath)
	if err := certs.reload(context.Background()); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	s := &ingressServer{ctx: ctx}
	s.https = newHTTPSServer(ctx, certs, func() *httpsState { return s.state.Load().https }, nil)
	go s.https.run()
	const keyAuthorization = "token.thumbprint"
	s.state.Store(&ingressState{https: s.https.buildState(&apigen.WorkerLocalNetState{Seq: 1,
		AcmeChallenges: []apigen.AcmeHttpChallenge{{Hostname: "app.test", Token: "token", KeyAuthorization: keyAuthorization, Method: apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01}},
		Ingress: []apigen.NetIngress{{Kind: apigen.IngressKind_INGRESS_KIND_HTTPS, Hostname: "app.test", Https: apigen.Some(apigen.HttpsNetIngress{
			PathPrefix: "/", CertID: "acme:app.test", Backends: []apigen.IngressBackend{{Address: "127.0.0.1", Port: 1}},
		})}},
	})})

	handshake := func(port uint16, config *tls.Config) (tls.ConnectionState, error) {
		serverConn, clientConn := net.Pipe()
		defer clientConn.Close()
		go s.handle(port, serverConn)
		_ = clientConn.SetDeadline(time.Now().Add(5 * time.Second))
		conn := tls.Client(clientConn, config)
		if err := conn.Handshake(); err != nil {
			return tls.ConnectionState{}, err
		}
		state := conn.ConnectionState()
		if config.NextProtos != nil {
			if _, err := conn.Read(make([]byte, 1)); err != io.EOF {
				t.Fatalf("after the challenge handshake the connection read %v, want it closed", err)
			}
		}
		return state, nil
	}

	state, err := handshake(443, &tls.Config{ServerName: "app.test", InsecureSkipVerify: true, NextProtos: []string{acmeTLSProtocol}})
	if err != nil {
		t.Fatalf("the challenge handshake: %v", err)
	}
	if state.NegotiatedProtocol != acmeTLSProtocol {
		t.Fatalf("negotiated protocol = %q, want %q", state.NegotiatedProtocol, acmeTLSProtocol)
	}
	leaf := state.PeerCertificates[0]
	if len(leaf.DNSNames) != 1 || leaf.DNSNames[0] != "app.test" {
		t.Fatalf("challenge certificate names = %v, want app.test alone", leaf.DNSNames)
	}
	digest := sha256.Sum256([]byte(keyAuthorization))
	want, _ := asn1.Marshal(digest[:])
	found := false
	for _, ext := range leaf.Extensions {
		if ext.Id.Equal(acmeIdentifierOID) {
			found = ext.Critical && bytes.Equal(ext.Value, want)
		}
	}
	if !found {
		t.Fatal("the challenge certificate has no critical acmeIdentifier extension with the digest of the key authorisation")
	}

	roots := x509.NewCertPool()
	roots.AppendCertsFromPEM(certPEM)
	state, err = handshake(443, &tls.Config{ServerName: "app.test", RootCAs: roots})
	if err != nil {
		t.Fatalf("a hello for the same hostname without the challenge protocol: %v", err)
	}
	served, err := tls.X509KeyPair(certPEM, keyPEM)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(state.PeerCertificates[0].Raw, served.Certificate[0]) {
		t.Fatal("a hello without the challenge protocol was given another certificate than the hostname's")
	}

	if _, err := handshake(8443, &tls.Config{ServerName: "app.test", InsecureSkipVerify: true, NextProtos: []string{acmeTLSProtocol}}); err == nil {
		t.Fatal("the challenge was answered on a port other than 443")
	}
	if _, err := handshake(443, &tls.Config{ServerName: "other.test", InsecureSkipVerify: true, NextProtos: []string{acmeTLSProtocol}}); err == nil {
		t.Fatal("the challenge was answered for a hostname with no answer")
	}
}

func acmeRouteInstance(routes ...apigen.Ingress) apigen.InstanceState {
	return apigen.InstanceState{Config: apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: routes}}}}}
}

func suppliedCertIngress(hostname string, ref apigen.SecretRef) apigen.Ingress {
	return apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{
		ContainerPort: 8080, CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Secret: &apigen.SecretCertSource{Secret: ref}}}),
	}}}}
}

func bundleEntries(bundle *apigen.CertBundle) map[string]string {
	out := make(map[string]string, len(bundle.Certs))
	for _, entry := range bundle.Certs {
		out[entry.CertID] = string(entry.Pem)
	}
	return out
}

func TestRenderCertBundleKeepsAnEntryUntilItsSuccessorIsHeld(t *testing.T) {
	supplied := apigen.SecretRef{SecretID: 4, Version: 1}
	items := []apigen.InstanceState{acmeRouteInstance(httpsIngress("app.test", 8080), suppliedCertIngress("own.test", supplied))}
	suppliedID := HTTPSCertID(items[0].Config.Deployment.Spec.Networking.Ingress[1].Config.Value.Https, "own.test")
	held := &apigen.CertBundle{Seq: 3, Certs: []apigen.CertBundleEntry{
		{CertID: "acme:app.test", Pem: []byte("old")},
		{CertID: "acme:gone.test", Pem: []byte("stale")},
	}}
	binding := map[string]apigen.ValueRef{"app.test": {ID: 9, Version: 2}}
	holds := func(refs ...apigen.ValueRef) CertSecretResolver {
		return CertSecretResolverFunc(func(ref apigen.ValueRef) (string, bool) {
			for _, r := range refs {
				if r == ref {
					return "pem of " + ref.String(), true
				}
			}
			return "", false
		})
	}
	ctx := context.Background()

	got := bundleEntries(RenderCertBundle(ctx, held, items, holds(), nil))
	if len(got) != 1 || got["acme:app.test"] != "old" {
		t.Fatalf("with no attempt known the bundle = %v, want the held entry of the served route alone", got)
	}
	got = bundleEntries(RenderCertBundle(ctx, held, items, nil, binding))
	if len(got) != 1 || got["acme:app.test"] != "old" {
		t.Fatalf("with no resolver the bundle = %v, want the held entry kept", got)
	}
	got = bundleEntries(RenderCertBundle(ctx, held, items, holds(), binding))
	if len(got) != 1 || got["acme:app.test"] != "old" {
		t.Fatalf("with the new certificate not held the bundle = %v, want the held entry kept", got)
	}
	got = bundleEntries(RenderCertBundle(ctx, held, items, holds(binding["app.test"], supplied.Ref()), binding))
	if len(got) != 2 || got["acme:app.test"] != "pem of "+binding["app.test"].String() || got[suppliedID] != "pem of "+supplied.Ref().String() {
		t.Fatalf("with both certificates held the bundle = %v, want both entries from their secrets", got)
	}
	if got := bundleEntries(RenderCertBundle(ctx, held, nil, holds(binding["app.test"]), binding)); len(got) != 0 {
		t.Fatalf("with no route the bundle = %v, want it empty", got)
	}
}

func readBundle(t *testing.T, path string) *apigen.CertBundle {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	bundle, err := apigen.DecodeCertBundle(b)
	if err != nil {
		t.Fatal(err)
	}
	return bundle
}

func TestNetStateWriterLeavesTheBundleUntilTheCertificateIsHeld(t *testing.T) {
	previousNetwork := network.Default
	network.SetDefault(network.New(network.GeneratePrefix(), 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	dir := t.TempDir()
	path := filepath.Join(dir, "netstate.pb")
	bundlePath := filepath.Join(dir, CertBundleFileName)
	stored := &apigen.CertBundle{Seq: 5, Certs: []apigen.CertBundleEntry{{CertID: "acme:app.test", Pem: []byte("old")}}}
	if err := WriteCertBundle(bundlePath, stored); err != nil {
		t.Fatal(err)
	}
	before, _ := os.ReadFile(bundlePath)

	route := acmeRouteInstance(httpsIngress("app.test", 8080))
	store := &netStateWriterStore{initial: []apigen.InstanceState{route}, current: []apigen.InstanceState{route}, updates: make(chan []apigen.InstanceState, 1)}
	holder := acmenode.NewHolder()
	ref := apigen.SecretRef{SecretID: 9, Version: 2}
	issued := apigen.AcmeIssuanceAttempt{ID: 1, Hostname: "app.test", State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED, Certificate: apigen.Some(apigen.AcmeIssuedCertificate{Secret: ref})}
	posted := apigen.AcmeIssuanceAttempt{ID: 2, Hostname: "app.test", State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED, AnsweringNodes: []uint64{1},
		Challenge: apigen.Some(apigen.AcmeChallengeAnswer{Token: "token", KeyAuthorization: "token.k"})}
	holder.Set(held(issued), false)
	var holdsSecret atomic.Bool
	certsHeld := make(chan struct{}, 1)
	served := make(chan []uint64, 16)
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		NetStateWriter{
			Store: store, NodeIdentifier: "node-a", Path: path, Acme: holder, CertsHeld: certsHeld,
			Certs: CertSecretResolverFunc(func(got apigen.ValueRef) (string, bool) {
				return "new", got == ref.Ref() && holdsSecret.Load()
			}),
			Served: func(ids []uint64) { served <- ids },
		}.Run(ctx)
		close(done)
	}()
	defer func() {
		cancel()
		<-done
	}()

	wantServed := func(want ...uint64) {
		t.Helper()
		deadline := time.After(2 * time.Second)
		for {
			select {
			case got := <-served:
				if len(got) == len(want) && (len(want) == 0 || got[0] == want[0]) {
					return
				}
			case <-deadline:
				t.Fatalf("the writer never reported serving %v", want)
			}
		}
	}
	wantServed()
	waitForNetState(t, path, func(state *apigen.WorkerLocalNetState) bool {
		return len(state.Ingress) == 1 && len(state.AcmeChallenges) == 0
	})
	if after, _ := os.ReadFile(bundlePath); !bytes.Equal(before, after) {
		t.Fatal("the writer rewrote the bundle at start though the node holds no certificate secret")
	}

	holder.Set(held(issued, posted), true)
	wantServed(2)
	waitForNetState(t, path, func(state *apigen.WorkerLocalNetState) bool {
		return len(state.AcmeChallenges) == 1 && state.AcmeChallenges[0].Token == "token"
	})
	if after, _ := os.ReadFile(bundlePath); !bytes.Equal(before, after) {
		t.Fatal("an attempt write changed the bundle though no new certificate is held")
	}

	holdsSecret.Store(true)
	certsHeld <- struct{}{}
	deadline := time.Now().Add(2 * time.Second)
	for {
		bundle := readBundle(t, bundlePath)
		if len(bundle.Certs) == 1 && string(bundle.Certs[0].Pem) == "new" && bundle.Seq > stored.Seq {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("bundle = %+v, want the entry replaced once the secret is held", bundle)
		}
		time.Sleep(10 * time.Millisecond)
	}

	store.setCurrent(nil)
	store.updates <- nil
	deadline = time.Now().Add(2 * time.Second)
	for len(readBundle(t, bundlePath).Certs) != 0 {
		if time.Now().After(deadline) {
			t.Fatal("the entry of a route no instance serves stayed in the bundle")
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// held is attempts as a projection holds them, each at version 1.
func held(attempts ...apigen.AcmeIssuanceAttempt) []apigen.NodeAcmeAttempt {
	out := make([]apigen.NodeAcmeAttempt, len(attempts))
	for i := range attempts {
		out[i] = apigen.NodeAcmeAttempt{Attempt: attempts[i], Version: 1}
	}
	return out
}
