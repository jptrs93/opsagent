package main

import (
	"fmt"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
)

// The Rust core delivers the latest publication independently of any
// assignment. Only the local proxy needs one route per HTTPS path.
type nodeIngress struct {
	Version uint32 `json:"version"`
	Ingress struct {
		ID       uint64                 `json:"id"`
		Hostname string                 `json:"hostname"`
		Listen   []apigen.IngressListen `json:"listen"`
		Config   struct {
			TLS *struct {
				HostPort apigen.Maybe[uint32] `json:"host_port"`
				Target   ingressTarget        `json:"target"`
			} `json:"tls_passthrough"`
			HTTPS *struct {
				CertSource apigen.Maybe[apigen.CertSource] `json:"cert_source"`
				Routes     []struct {
					apigen.HttpsConfig
					Target ingressTarget `json:"target"`
				} `json:"routes"`
			} `json:"https"`
		} `json:"config"`
	} `json:"ingress"`
}

type ingressTarget struct {
	DeploymentID  uint64 `json:"deployment_id"`
	ContainerPort uint32 `json:"container_port"`
}

func (n nodeIngress) publication() (netmapstate.Ingress, error) {
	i := n.Ingress
	var group netmapstate.Ingress
	appendRoute := func(value apigen.IngressConfigValueOneof) {
		group.Routes = append(group.Routes, apigen.Ingress{
			Hostname: i.Hostname, Listen: i.Listen, Config: apigen.IngressConfig{Value: value},
		})
	}
	tls, https := i.Config.TLS, i.Config.HTTPS
	switch {
	case tls != nil && https == nil:
		group.DeploymentID = tls.Target.DeploymentID
		appendRoute(apigen.IngressConfigValueOneof{TlsPassthrough: &apigen.TlsPassthroughConfig{
			HostPort: tls.HostPort, ContainerPort: tls.Target.ContainerPort,
		}})
	case https != nil && tls == nil && len(https.Routes) != 0:
		group.DeploymentID = https.Routes[0].Target.DeploymentID
		for _, route := range https.Routes {
			if route.Target.DeploymentID != group.DeploymentID {
				return group, fmt.Errorf("ingress %d has multiple target deployments", i.ID)
			}
			cfg := route.HttpsConfig
			cfg.CertSource = https.CertSource
			cfg.ContainerPort = route.Target.ContainerPort
			appendRoute(apigen.IngressConfigValueOneof{Https: &cfg})
		}
	default:
		return group, fmt.Errorf("invalid ingress %d version %d", i.ID, n.Version)
	}
	return group, nil
}
