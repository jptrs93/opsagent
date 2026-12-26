//go:build linux

package network

import (
	"bytes"
	"fmt"
	"log/slog"
	"net/netip"

	"github.com/google/nftables"
	"github.com/vishvananda/netlink"
)

func (m *Manager) adoptKernelNetsLocked(c *nftables.Conn) error {
	adopted := map[string]*ContainerNet{}
	if m.hasPrefix {
		pairs6, err := kernelSrcOK(c, nftables.TableFamilyIPv6)
		if err != nil {
			return err
		}
		pairs4, err := kernelSrcOK(c, nftables.TableFamilyIPv4)
		if err != nil {
			return err
		}
		for veth, addrs := range pairs6 {
			link, err := netlink.LinkByName(veth)
			if _, missing := err.(netlink.LinkNotFoundError); missing {
				continue
			}
			if err != nil {
				return fmt.Errorf("resolving veth %s: %w", veth, err)
			}
			cn := &ContainerNet{HostVeth: veth, HostVethIndex: link.Attrs().Index}
			for _, addr := range addrs {
				decoded, err := m.prefix.ParseAddr(addr)
				if err != nil {
					cn = nil
					break
				}
				if decoded.IsOutbound() {
					cn.OutboundAddr = addr
					continue
				}
				cn.InboundAddr = addr
				cn.DeploymentID = decoded.DeploymentID
				if decoded.SpaceID == SystemSpaceID && decoded.DeploymentID == m.nodeID {
					cn.DeploymentID = NetproxyDeploymentID
				}
			}
			if cn == nil {
				continue
			}
			for _, addr := range pairs4[veth] {
				cn.V4 = addr
			}
			adopted[veth] = cn
		}
	}
	m.adoptedNets = adopted
	m.nftAdopted = true
	if len(adopted) > 0 {
		slog.InfoContext(m.ctx, fmt.Sprintf("adopted the filter state of %d attachments the kernel holds", len(adopted)))
	}
	return nil
}

func kernelSrcOK(c *nftables.Conn, family nftables.TableFamily) (map[string][]netip.Addr, error) {
	tables, err := c.ListTablesOfFamily(family)
	if err != nil {
		return nil, fmt.Errorf("listing nftables tables: %w", err)
	}
	pairs := map[string][]netip.Addr{}
	for _, table := range tables {
		if table.Name != NftTableName {
			continue
		}
		sets, err := c.GetSets(table)
		if err != nil {
			return nil, fmt.Errorf("listing nftables sets: %w", err)
		}
		for _, set := range sets {
			if set.Name != NftSetSrcOK {
				continue
			}
			elems, err := c.GetSetElements(set)
			if err != nil {
				return nil, fmt.Errorf("reading set %s: %w", set.Name, err)
			}
			for _, elem := range elems {
				veth := string(bytes.TrimRight(elem.Key[:16], "\x00"))
				addr, _ := netip.AddrFromSlice(elem.Key[16:])
				pairs[veth] = append(pairs[veth], addr)
			}
		}
	}
	return pairs, nil
}

func (m *Manager) pruneAdoptedNetsLocked() {
	if len(m.adoptedNets) == 0 {
		return
	}
	tracked := make(map[string]struct{}, len(m.filterNets))
	for _, cn := range m.filterNets {
		tracked[cn.HostVeth] = struct{}{}
	}
	for veth, cn := range m.adoptedNets {
		if _, ok := tracked[veth]; ok {
			delete(m.adoptedNets, veth)
			continue
		}
		link, err := netlink.LinkByName(veth)
		if _, missing := err.(netlink.LinkNotFoundError); missing || (err == nil && link.Attrs().Index != cn.HostVethIndex) {
			delete(m.adoptedNets, veth)
		}
	}
}

func (m *Manager) adoptedVeth(veth string) bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	_, ok := m.adoptedNets[veth]
	return ok
}
