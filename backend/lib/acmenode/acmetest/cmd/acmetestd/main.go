// Command acmetestd serves the acmetest CA for the VM harness. It validates
// a challenge over the network and signs with the CA it is given.
package main

import (
	"crypto"
	"crypto/x509"
	"encoding/pem"
	"errors"
	"flag"
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"strings"

	"github.com/jptrs93/opsagent/backend/lib/acmenode/acmetest"
)

type resolveFlag map[string][]string

func (r resolveFlag) String() string { return fmt.Sprint(map[string][]string(r)) }

func (r resolveFlag) Set(value string) error {
	hostname, targets, ok := strings.Cut(value, "=")
	if !ok || hostname == "" || targets == "" {
		return errors.New("want hostname=target[,target]")
	}
	r[hostname] = append(r[hostname], strings.Split(targets, ",")...)
	return nil
}

func readCA(certPath, keyPath string) (*x509.Certificate, crypto.Signer, error) {
	certPEM, err := os.ReadFile(certPath)
	if err != nil {
		return nil, nil, err
	}
	block, _ := pem.Decode(certPEM)
	if block == nil {
		return nil, nil, fmt.Errorf("%s holds no PEM block", certPath)
	}
	cert, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return nil, nil, err
	}
	keyPEM, err := os.ReadFile(keyPath)
	if err != nil {
		return nil, nil, err
	}
	block, _ = pem.Decode(keyPEM)
	if block == nil {
		return nil, nil, fmt.Errorf("%s holds no PEM block", keyPath)
	}
	var key any
	switch block.Type {
	case "RSA PRIVATE KEY":
		key, err = x509.ParsePKCS1PrivateKey(block.Bytes)
	case "EC PRIVATE KEY":
		key, err = x509.ParseECPrivateKey(block.Bytes)
	default:
		key, err = x509.ParsePKCS8PrivateKey(block.Bytes)
	}
	if err != nil {
		return nil, nil, err
	}
	signer, ok := key.(crypto.Signer)
	if !ok {
		return nil, nil, fmt.Errorf("%s holds no signing key", keyPath)
	}
	return cert, signer, nil
}

func main() {
	resolve := resolveFlag{}
	listen := flag.String("listen", ":14000", "address to serve on")
	baseURL := flag.String("base-url", "", "the URL nodes reach this server at")
	caCert := flag.String("ca-cert", "", "PEM certificate of the CA that signs")
	caKey := flag.String("ca-key", "", "PEM key of the CA that signs")
	flag.Var(resolve, "resolve", "hostname=target[,target]: validate the hostname at the addresses of each target; repeatable")
	flag.Parse()
	if *baseURL == "" || *caCert == "" || *caKey == "" {
		log.Fatal("-base-url, -ca-cert and -ca-key are required")
	}
	cert, key, err := readCA(*caCert, *caKey)
	if err != nil {
		log.Fatal(err)
	}
	server := acmetest.NewHandler(*baseURL, cert, key)
	dial := acmetest.Dial{Resolve: func(hostname string) ([]string, error) {
		targets, ok := resolve[hostname]
		if !ok {
			targets = []string{hostname}
		}
		var addresses []string
		for _, target := range targets {
			found, err := net.LookupHost(target)
			if err != nil {
				return nil, err
			}
			addresses = append(addresses, found...)
		}
		return addresses, nil
	}}
	server.Validate = func(c acmetest.Challenge) error {
		err := dial.Validate(c)
		if err != nil {
			log.Printf("%s for %s refused: %v", c.Type, c.Hostname, err)
		} else {
			log.Printf("%s for %s validated", c.Type, c.Hostname)
		}
		return err
	}
	log.Printf("acmetestd serving %s/dir on %s", strings.TrimRight(*baseURL, "/"), *listen)
	log.Fatal(http.ListenAndServe(*listen, server))
}
