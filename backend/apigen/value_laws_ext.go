package apigen

import (
	"slices"
	"strings"
	"unicode/utf8"
)

// The value laws of the data model, written by hand: a law that reads the
// value of an entity and nothing else. A function checks one type or one
// scalar, with the place of the value in its entity, and the field tags of
// a place are those of the data model. The same walk finds a value that is
// not of its type.

// ValueCheck is what the value of an entity breaks by itself.
type ValueCheck struct {
	// Laws is the value laws the entity breaks.
	Laws Violations
	// NotOfType is the places whose value is not of its type: a union with
	// no alternative, an enum value that is not a case, bytes of another
	// length than the type has.
	NotOfType []Path
}

func (c *ValueCheck) law(l Law, at ...At) { c.Laws.Add(l, at...) }

func (c *ValueCheck) notOfType(at At) { c.NotOfType = append(c.NotOfType, at.Path()) }

// OK reports whether the value breaks nothing.
func (c *ValueCheck) OK() bool { return len(c.Laws) == 0 && len(c.NotOfType) == 0 }

// CheckValue checks the entity against its type and the value laws of the
// data model. It covers the entity types whose laws are written here: a
// space, a directory, a plain value, an asset, a node, a deployment, a
// grant, a grant template, the three policy types, the system config, an
// ACME issuance attempt, an agent session invite and the three chunk types.
func (e *CoreEntity) CheckValue() ValueCheck {
	var c ValueCheck
	at := At{}
	switch v := e.Value; {
	case v.Space != nil:
		v.Space.checkValue(&c, at)
	case v.VaultDirectory != nil:
		v.VaultDirectory.checkValue(&c, at)
	case v.AssetDirectory != nil:
		v.AssetDirectory.checkValue(&c, at)
	case v.Secret != nil:
		v.Secret.checkValue(&c, at)
	case v.PlainValue != nil:
		v.PlainValue.checkValue(&c, at)
	case v.Asset != nil:
		v.Asset.checkValue(&c, at)
	case v.Node != nil:
		v.Node.checkValue(&c, at)
	case v.Deployment != nil:
		v.Deployment.checkValue(&c, at)
	case v.AuthzGrant != nil:
		v.AuthzGrant.checkValue(&c, at)
	case v.AuthzGrantTemplate != nil:
		v.AuthzGrantTemplate.checkValue(&c, at)
	case v.NetworkPolicy != nil:
		v.NetworkPolicy.checkValue(&c, at)
	case v.SpaceDomainPolicy != nil:
		v.SpaceDomainPolicy.checkValue(&c, at)
	case v.NodeAccessPolicy != nil:
		v.NodeAccessPolicy.checkValue(&c, at)
	case v.NodeProfile != nil:
		v.NodeProfile.checkValue(&c, at)
	case v.ServiceAccount != nil:
		lawLabel(&c, at.F(2), v.ServiceAccount.Name)
	case v.InstanceSession != nil:
		if s := v.InstanceSession; s.ServiceAccountID == 0 || s.InstanceID == 0 || s.NodeID == 0 {
			c.law(LawInstanceSessionNamesItsParts, at)
		}
		if len(v.InstanceSession.SecretHash) != 32 {
			c.notOfType(at.F(5))
		}
	case v.AgentSessionInvite != nil:
		i := v.AgentSessionInvite
		if i.MaxUses.Present {
			lawPositiveU32(&c, at.F(4), i.MaxUses.Value)
			if i.Uses > i.MaxUses.Value {
				c.law(LawAgentSessionInviteUsesWithinLimit, at.F(5))
			}
		}
		if i.ExpiresAt.IsZero() {
			c.law(LawAgentSessionInviteStatesItsExpiry, at.F(6))
		}
	case v.SystemConfig != nil:
		v.SystemConfig.checkValue(&c, at)
	case v.AcmeIssuanceAttempt != nil:
		v.AcmeIssuanceAttempt.checkValue(&c, at)
	case v.LogChunk != nil:
		v.LogChunk.checkValue(&c, at)
	case v.DeploymentMetricsChunk != nil:
		v.DeploymentMetricsChunk.checkValue(&c, at)
	case v.NodeMetricsChunk != nil:
		v.NodeMetricsChunk.checkValue(&c, at)
	}
	return c
}

func trimmed(s string) bool { return s == strings.TrimSpace(s) }

// caseOf reports whether v is a case of an enum whose cases are the numbers
// from first to last.
func caseOf[E ~int32](v, first, last E) bool { return v >= first && v <= last }

// The laws of the scalars. Each takes the place of the value.

func lawPort(c *ValueCheck, at At, v uint32) {
	if v < 1 || v > 65535 {
		c.law(LawPortInRange, at)
	}
}

func lawPositiveU32(c *ValueCheck, at At, v uint32) {
	if v < 1 {
		c.law(LawPositiveU32Positive, at)
	}
}

func lawPositiveU64(c *ValueCheck, at At, v uint64) {
	if v < 1 {
		c.law(LawPositiveU64Positive, at)
	}
}

func lawSpaceNumber(c *ValueCheck, at At, id uint64) {
	if id > 65535 {
		c.law(LawSpaceNumberFits16Bits, at)
	}
}

func lawName(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawNameNotEmpty, at)
	}
	if utf8.RuneCountInString(s) > 64 {
		c.law(LawNameMaxLength, at)
	}
	if !trimmed(s) {
		c.law(LawNameTrimmed, at)
	}
}

func lawLabel(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawLabelNotEmpty, at)
	}
	if !trimmed(s) {
		c.law(LawLabelTrimmed, at)
	}
}

func lawFileName(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawFileNameNotEmpty, at)
	}
	if utf8.RuneCountInString(s) > 255 {
		c.law(LawFileNameMaxLength, at)
	}
	if s == "." || s == ".." {
		c.law(LawFileNameNotADotName, at)
	}
	if strings.ContainsAny(s, "/\\\x00") {
		c.law(LawFileNameNoSeparator, at)
	}
	if !trimmed(s) {
		c.law(LawFileNameTrimmed, at)
	}
}

func lawNonEmptyString(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawNonEmptyStringNotEmpty, at)
	}
}

// CanonicalHostname reports whether s is a hostname in the one form the
// state holds: lower case labels of 1 to 63 letters, digits and inner
// hyphens, with no trailing dot.
func CanonicalHostname(s string) bool {
	if s == "" {
		return false
	}
	for _, label := range strings.Split(s, ".") {
		if len(label) == 0 || len(label) > 63 || label[0] == '-' || label[len(label)-1] == '-' {
			return false
		}
		for _, r := range label {
			if (r < 'a' || r > 'z') && (r < '0' || r > '9') && r != '-' {
				return false
			}
		}
	}
	return true
}

func lawHostname(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawHostnameNotEmpty, at)
		return
	}
	if utf8.RuneCountInString(s) > 253 {
		c.law(LawHostnameMaxLength, at)
	}
	if !CanonicalHostname(s) {
		c.law(LawHostnameCanonical, at)
	}
}

func (a *AcmeIssuanceAttempt) checkValue(c *ValueCheck, at At) {
	lawHostname(c, at.F(2), a.Hostname)
	lawPositiveU32(c, at.F(3), a.Attempt)
	if !caseOf(a.Method, AcmeChallenge_ACME_CHALLENGE_HTTP_01, AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01) {
		c.notOfType(at.F(4))
	}
	if !caseOf(a.State, AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED, AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED) {
		c.notOfType(at.F(7))
	}
	if len(a.AnsweringNodes) == 0 {
		c.law(LawAcmeIssuanceAttemptAnsweringNodesNotEmpty, at.F(6))
	}
	if !slices.Contains(a.AnsweringNodes, a.Initiator) {
		c.law(LawAcmeIssuanceAttemptInitiatorAnswers, at.F(5))
	}
	if a.State.ServesAnswer() && !a.Challenge.Present {
		c.law(LawAcmeIssuanceAttemptChallengeWhenPosted, at.F(8))
	}
	if a.Challenge.Present {
		lawNonEmptyString(c, at.F(8).F(1), a.Challenge.Value.Token)
		lawNonEmptyString(c, at.F(8).F(2), a.Challenge.Value.KeyAuthorization)
	}
	issued := a.State == AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
	if issued != a.Certificate.Present {
		c.law(LawAcmeIssuanceAttemptCertificateWhenIssued, at.F(9))
	}
	if a.Certificate.Present {
		a.Certificate.Value.Secret.checkValue(c, at.F(9).F(1))
	}
	failed := a.State == AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
	if failed != a.Failure.Present {
		c.law(LawAcmeIssuanceAttemptFailureWhenFailed, at.F(10))
	}
}

func (r *SecretRef) checkValue(c *ValueCheck, at At) { lawPositiveU32(c, at.F(2), r.Version) }

func (r *PlainValueRef) checkValue(c *ValueCheck, at At) { lawPositiveU32(c, at.F(2), r.Version) }

func (r *AssetRef) checkValue(c *ValueCheck, at At) { lawPositiveU32(c, at.F(2), r.Version) }

// checkValue is the type of an address: one alternative, with the octets of
// its family. at is the place of the union.
func (a *IpAddress) checkValue(c *ValueCheck, at At) {
	switch {
	case a.Value.Ipv4 != nil:
		if len(a.Value.Ipv4.Octets) != 4 {
			c.notOfType(at.Alt(1).F(1))
		}
	case a.Value.Ipv6 != nil:
		if len(a.Value.Ipv6.Octets) != 16 {
			c.notOfType(at.Alt(2).F(1))
		}
	default:
		c.notOfType(at)
	}
}

func (s *Space) checkValue(c *ValueCheck, at At) {
	lawSpaceNumber(c, at.F(1), s.ID)
	lawLabel(c, at.F(2), s.Name)
}

func (d *VaultDirectory) checkValue(c *ValueCheck, at At) {
	lawFileName(c, at.F(3), d.Key)
	if d.ParentID.Present && d.ParentID.Value == d.ID {
		c.law(LawVaultDirectoryNotOwnParent, at.F(4))
	}
	if d.SpaceID == 0 {
		c.law(LawReferencesNamedExistsWhenWritten, at.F(2))
	}
}

func (d *AssetDirectory) checkValue(c *ValueCheck, at At) {
	lawFileName(c, at.F(3), d.Key)
	if d.ParentID.Present && d.ParentID.Value == d.ID {
		c.law(LawAssetDirectoryNotOwnParent, at.F(4))
	}
	if d.SpaceID == 0 {
		c.law(LawReferencesNamedExistsWhenWritten, at.F(2))
	}
}

func (s *Secret) checkValue(c *ValueCheck, at At) {
	lawFileName(c, at.F(2).F(1), s.Fs.Key)
	if s.SpaceID == 0 && s.Fs.DirectoryID.Present {
		c.law(LawSecretSystemSecretHasNoDirectory, at.F(2).F(2))
	}
}

func (p *PlainValue) checkValue(c *ValueCheck, at At) {
	lawFileName(c, at.F(2).F(1), p.Fs.Key)
	if p.SpaceID == 0 {
		c.law(LawReferencesNamedExistsWhenWritten, at.F(3))
	}
}

func (a *Asset) checkValue(c *ValueCheck, at At) {
	lawFileName(c, at.F(2).F(1), a.Fs.Key)
	lawNonEmptyString(c, at.F(6), a.StorageKey)
	if len(a.Sha256) != 32 {
		c.notOfType(at.F(5))
	}
}

func (n *Node) checkValue(c *ValueCheck, at At) {
	if !caseOf(n.Status, NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED, NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED) {
		c.notOfType(at.F(2))
	}
	for i, role := range n.Operator.Roles {
		if !caseOf(role, NodeRole_NODE_ROLE_PRIMARY, NodeRole_NODE_ROLE_SECONDARY) {
			c.notOfType(at.F(4).F(2).I(i))
		}
	}
	n.Reported.UnderlayAddress.checkValue(c, at.F(5).F(2))
	for i := range n.Reported.HostAddresses {
		n.Reported.HostAddresses[i].checkValue(c, at.F(5).F(4).I(i))
	}
	if a := n.Reported.Architecture; a.Present && !caseOf(a.Value, CpuArchitecture_CPU_ARCHITECTURE_AMD64, CpuArchitecture_CPU_ARCHITECTURE_ARM64) {
		c.notOfType(at.F(5).F(6))
	}
	if n.Reported.Capacity.Present {
		n.Reported.Capacity.Value.checkValue(c, at.F(5).F(7))
	}
	if a := n.Reported.Agent; a.Present {
		lawNonEmptyString(c, at.F(5).F(8).F(1), a.Value.Version)
	}
	if s := n.Software; s.Present {
		lawNonEmptyString(c, at.F(8).F(1).F(1), s.Value.Agent.Version)
		lawNonEmptyString(c, at.F(8).F(2).F(1), s.Value.Net.Version)
	}
	lawLabel(c, at.F(4).F(1), n.Operator.Name)
	drained := n.Status == NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING ||
		n.Status == NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
	if drained && slices.Contains(n.Operator.Roles, NodeRole_NODE_ROLE_PRIMARY) {
		c.law(LawNodePrimaryNotDrained, at.F(2))
	}
}

func (n *NodeCapacity) checkValue(c *ValueCheck, at At) {
	lawPositiveU32(c, at.F(1), n.CpuCount)
	lawPositiveU64(c, at.F(2), n.MemoryBytes)
	lawPositiveU64(c, at.F(3), n.DiskBytes)
	for i := range n.Devices {
		d, place := &n.Devices[i], at.F(4).I(i)
		if !caseOf(d.Kind, DeviceKind_DEVICE_KIND_NVIDIA_GPU, DeviceKind_DEVICE_KIND_NVIDIA_GPU) {
			c.notOfType(place.F(1))
		}
		lawNonEmptyString(c, place.F(2), d.ID)
		lawNonEmptyString(c, place.F(3), d.Model)
		if d.MemoryBytes.Present {
			lawPositiveU64(c, place.F(4), d.MemoryBytes.Value)
		}
		if i > 0 && compareDevices(&n.Devices[i-1], d) >= 0 {
			c.law(LawNodeCapacityDevicesSortedUnique, at.F(4))
		}
	}
}
