package migrate

import (
	"errors"
	"fmt"
	"github.com/jptrs93/opsagent/backend/lib/custody"
	"slices"
	"time"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

func (c *converter) entity(v *old.CoreEntityValueOneof) (dm.Entity, *dm.AssetContent, error) {
	switch {
	case v.Deployment != nil:
		d, err := c.deployment(v.Deployment)
		return d, nil, err
	case v.Instance != nil:
		x := v.Instance
		return &dm.Instance{
			ID:              x.ID,
			NodeID:          x.NodeID,
			InstanceOrdinal: x.InstanceOrdinal,
			State:           dm.InstanceTarget(x.State + 1),
			Deployment:      dm.DeploymentRef{DeploymentID: x.Deployment.DeploymentID, Version: x.Deployment.Version},
			PendingResource: nonzero(dm.PendingResource(x.PendingResource)),
			Ending:          nonzero(dm.InstanceEnding(x.Ending)),
		}, nil, nil
	case v.Node != nil:
		n, err := node(v.Node)
		if err != nil {
			return nil, nil, err
		}
		n.SigningPublicKey = c.founding.NodeSigningPublicKeys[n.ID]
		if len(n.SigningPublicKey) != 32 {
			return nil, nil, fmt.Errorf("missing signing public key for node %d", n.ID)
		}
		// The Go primary runs the workloads of its own node in process, and
		// states no worker role for it.
		if n.ID == c.primary {
			n.Operator.Worker = true
			if c.keys != nil {
				n.Reported.Identifier = custody.MemberIdentifier(c.keys.Master)
			}
		}
		return n, nil, nil
	case v.Secret != nil:
		x := v.Secret
		if !x.Sealed.Present || len(x.Value) > 0 {
			return nil, nil, errors.New("expected sealed secret")
		}
		s := x.Sealed.Value
		secret := &dm.Secret{
			ID:          x.ID,
			Key:         x.Fs.Key,
			SpaceID:     nonzero(x.SpaceID),
			DirectoryID: optional(x.Fs.DirectoryID),
			Sealed:      &dm.SecretSealed{PrimarySealed: &dm.PrimarySealed{MasterKeyVersion: s.SmkVersion, Ciphertext: s.Ciphertext, Nonce: s.Nonce}},
		}
		if c.keys != nil {
			var err error
			if secret.Sealed, err = c.reseal(x); err != nil {
				return nil, nil, err
			}
		}
		return secret, nil, nil
	case v.PlainValue != nil:
		x := v.PlainValue
		return &dm.PlainValue{ID: x.ID, Key: x.Fs.Key, SpaceID: x.SpaceID, DirectoryID: optional(x.Fs.DirectoryID), Value: x.Value}, nil, nil
	case v.Asset != nil:
		x := v.Asset
		if len(x.Sha256) != 32 {
			return nil, nil, errors.New("invalid asset digest")
		}
		content := c.contents[x.StorageKey]
		var added *dm.AssetContent
		if content == nil {
			c.Contents++
			content = &dm.AssetContent{
				ID:         c.Contents,
				StorageKey: x.StorageKey,
				Sha256:     [32]byte(x.Sha256),
				SizeBytes:  x.SizeBytes,
				State:      dm.AssetContentState{Attached: &dm.Attached{}},
			}
			if c.archives[x.StorageKey] {
				content.Archive = &dm.AssetArchive{SettingsVersion: c.finalSettings}
				c.Archived++
			}
			c.contents[x.StorageKey] = content
			added = content
		} else if content.Sha256 != [32]byte(x.Sha256) || content.SizeBytes != x.SizeBytes {
			return nil, nil, errors.New("conflicting storage identities")
		}
		return &dm.Asset{ID: x.ID, Key: x.Fs.Key, DirectoryID: optional(x.Fs.DirectoryID), SpaceID: x.SpaceID, ContentID: content.ID}, added, nil
	case v.Space != nil:
		return &dm.Space{ID: v.Space.ID, Name: v.Space.Name}, nil, nil
	case v.User != nil:
		x := v.User
		u := &dm.User{
			ID:           x.ID,
			Name:         nonzero(x.Name.Value),
			Email:        nonzero(x.Email.Value),
			PasswordHash: nonzero(x.PasswordHash.Value),
			Status:       dm.UserStatus(x.Status),
			Invite:       optional(x.Invite),
		}
		u.Authentication.WebAuthnID = x.Authentication.WebAuthnID
		return u, nil, nil
	case v.VaultDirectory != nil:
		x := v.VaultDirectory
		return &dm.VaultDirectory{ID: x.ID, SpaceID: x.SpaceID, Key: x.Key, ParentID: optional(x.ParentID)}, nil, nil
	case v.AssetDirectory != nil:
		x := v.AssetDirectory
		return &dm.AssetDirectory{ID: x.ID, SpaceID: x.SpaceID, Key: x.Key, ParentID: optional(x.ParentID)}, nil, nil
	case v.SystemConfig != nil:
		x, err := c.settings(v.SystemConfig)
		return x, nil, err
	case v.UserSession != nil:
		x := v.UserSession
		return &dm.UserSession{
			ID:                x.ID,
			SessionID:         x.SessionID,
			UserID:            x.UserID,
			ExpiresAt:         x.ExpiresAt.UnixMilli(),
			RevokedAt:         millis(x.RevokedAt),
			RequestingAddress: x.RequestingAddress,
			UserAgent:         x.UserAgent,
			TokenHash:         optional(x.TokenHash),
		}, nil, nil
	case v.AgentSession != nil:
		x := v.AgentSession
		a := &dm.AgentSession{
			ID:                x.ID,
			SessionID:         x.SessionID,
			UserID:            x.UserID,
			Status:            dm.AgentSessionStatus(x.Status),
			ApprovedAt:        millis(x.ApprovedAt),
			RequestingAddress: x.RequestingAddress,
			ApprovalCode:      optional(x.ApprovalCode),
			Invite:            optional(x.Invite),
		}
		if x.Token.Present {
			t := x.Token.Value
			a.Token = &dm.AgentToken{Hash: optional(t.Hash), Prefix: t.Prefix, ExpiresAt: t.ExpiresAt.UnixMilli()}
		}
		return a, nil, nil
	case v.InstanceSession != nil:
		x := v.InstanceSession
		if len(x.SecretHash) != 32 {
			return nil, nil, errors.New("invalid session hash")
		}
		return &dm.InstanceSession{
			ID:               x.ID,
			ServiceAccountID: x.ServiceAccountID,
			InstanceID:       x.InstanceID,
			NodeID:           x.NodeID,
			SecretHash:       [32]byte(x.SecretHash),
		}, nil, nil
	case v.AgentSessionInvite != nil:
		x := v.AgentSessionInvite
		return &dm.AgentSessionInvite{
			ID:        x.ID,
			Label:     nonzero(x.Label),
			MaxUses:   optional(x.MaxUses),
			Uses:      x.Uses,
			ExpiresAt: x.ExpiresAt.UnixMilli(),
			RevokedAt: millis(x.RevokedAt),
			LinkKey:   x.LinkKey,
			UserID:    x.UserID,
		}, nil, nil
	case v.NodeInvite != nil:
		x := v.NodeInvite
		return &dm.NodeInvite{
			ID:        x.ID,
			Label:     nonzero(x.Label),
			MaxUses:   optional(x.MaxUses),
			Uses:      x.Uses,
			ExpiresAt: millis(x.ExpiresAt),
			RevokedAt: millis(x.RevokedAt),
			LinkKey:   x.LinkKey,
		}, nil, nil
	case v.UserInvite != nil:
		x := v.UserInvite
		invite := &dm.UserInvite{
			ID:        x.ID,
			Label:     nonzero(x.Label),
			MaxUses:   optional(x.MaxUses),
			Uses:      x.Uses,
			ExpiresAt: x.ExpiresAt.UnixMilli(),
			RevokedAt: millis(x.RevokedAt),
			LinkKey:   x.LinkKey,
		}
		for _, offer := range x.Grants {
			g, err := grantSource(offer)
			if err != nil {
				return nil, nil, err
			}
			invite.Grants = append(invite.Grants, dm.UserInviteGrants(g))
		}
		return invite, nil, nil
	case v.UserRecovery != nil:
		x := v.UserRecovery
		return &dm.UserRecovery{
			ID:         x.ID,
			UserID:     x.UserID,
			ExpiresAt:  x.ExpiresAt.UnixMilli(),
			RevokedAt:  millis(x.RevokedAt),
			RedeemedAt: millis(x.RedeemedAt),
			LinkKey:    x.LinkKey,
		}, nil, nil
	case v.ServiceAccount != nil:
		return &dm.ServiceAccount{ID: v.ServiceAccount.ID, Name: v.ServiceAccount.Name}, nil, nil
	case v.NixStoreReset != nil:
		return &dm.NixStoreGeneration{ID: v.NixStoreReset.ID, Repo: v.NixStoreReset.Repo}, nil, nil
	case v.NodeProfile != nil:
		x := v.NodeProfile
		profile := &dm.NodeProfile{ID: x.ID, Name: x.Name}
		if x.Sudo.Present {
			profile.Sudo = &dm.Sudo{PasswordlessUsers: x.Sudo.Value.PasswordlessUsers}
		}
		if x.Ssh.Present {
			s := x.Ssh.Value
			profile.Ssh = &dm.SshServer{PasswordAuthentication: s.PasswordAuthentication, Mode: dm.SshKeysMode(s.Mode)}
			for _, a := range s.Access {
				access := dm.SshAccess{Users: a.Users}
				for _, k := range a.AuthorizedKeys {
					access.AuthorizedKeys = append(access.AuthorizedKeys, dm.AuthorizedKey{Key: k.Key, Comment: k.Comment})
				}
				profile.Ssh.Access = append(profile.Ssh.Access, access)
			}
		}
		return profile, nil, nil
	case v.AcmeIssuanceAttempt != nil:
		x := v.AcmeIssuanceAttempt
		a := &dm.AcmeIssuanceAttempt{
			ID:             x.ID,
			Hostname:       x.Hostname,
			Attempt:        x.Attempt,
			Method:         dm.AcmeChallenge(x.Method),
			Initiator:      x.Initiator,
			AnsweringNodes: x.AnsweringNodes,
			State:          dm.AcmeIssuanceState(x.State),
		}
		if x.Challenge.Present {
			s := x.Challenge.Value
			a.Challenge = &dm.AcmeChallengeAnswer{Token: s.Token, KeyAuthorization: s.KeyAuthorization}
		}
		if x.Certificate.Present {
			s := x.Certificate.Value
			a.Certificate = &dm.AcmeIssuedCertificate{Secret: c.secret(s.Secret), NotAfter: s.NotAfter.UnixMilli(), NotBefore: s.NotBefore.UnixMilli()}
		}
		if x.Failure.Present {
			s := x.Failure.Value
			a.Failure = &dm.AcmeIssuanceFailure{Reason: s.Reason, RetryAfter: s.RetryAfter.UnixMilli()}
		}
		for _, r := range x.ReadyReports {
			a.ReadyReports = append(a.ReadyReports, dm.AcmeChallengeReadyReport{Node: r.Node, Time: r.Time.UnixMilli()})
		}
		return a, nil, nil
	case v.InstanceStatus != nil:
		x := v.InstanceStatus
		return &dm.InstanceStatus{
			InstanceID: x.InstanceID,
			UpdatedAt:  observed(x.UpdatedAt),
			Preparer:   preparer(x.Preparer),
			Runner:     runner(x.Runner),
		}, nil, nil
	case v.NodeObservedStatus != nil:
		x := v.NodeObservedStatus
		return &dm.NodeObservedStatus{
			NodeID:          x.NodeID,
			UpdatedAt:       observed(x.UpdatedAt),
			IsConnected:     x.IsConnected,
			LastConnectedAt: millis(x.LastConnectedAt),
			RemoteAddress:   x.RemoteAddress,
		}, nil, nil
	case v.NodeReportedStatus != nil:
		x := v.NodeReportedStatus
		n := &dm.NodeReportedStatus{NodeID: x.NodeID, NodeVersion: x.NodeVersion, RuntimeVersions: x.RuntimeVersions}
		if x.Profile.Present {
			p := x.Profile.Value
			n.Profile = &dm.AppliedProfile{ProfileID: p.ProfileID, Version: p.Version, MissingAccounts: p.MissingAccounts}
		}
		if x.Proxy.Present {
			p := x.Proxy.Value
			n.Proxy = &dm.ProxyStatus{Version: p.Version, Runner: runner(p.Runner), Preparer: preparer(p.Preparer)}
		}
		for _, f := range x.Failures {
			n.Failures = append(n.Failures, dm.ReconcileFailure{Part: dm.ReconcilePart(f.Part), Reason: f.Reason})
		}
		return n, nil, nil
	case v.LogChunk != nil:
		x := v.LogChunk
		if len(x.Sha256) != 32 {
			return nil, nil, errors.New("invalid log digest")
		}
		return &dm.LogChunk{
			ID:           x.ID,
			NodeID:       x.NodeID,
			DeploymentID: x.DeploymentID,
			Day:          x.Day,
			Level:        x.Level,
			Seq:          x.Seq,
			MinTime:      x.MinTime,
			MaxTime:      x.MaxTime,
			RowCount:     x.RowCount,
			SizeBytes:    x.SizeBytes,
			Sha256:       [32]byte(x.Sha256),
			Location:     c.location(x.Location),
		}, nil, nil
	case v.DeploymentMetricsChunk != nil:
		x := v.DeploymentMetricsChunk
		if len(x.Sha256) != 32 {
			return nil, nil, errors.New("invalid metrics digest")
		}
		return &dm.DeploymentMetricsChunk{
			ID:           x.ID,
			NodeID:       x.NodeID,
			DeploymentID: x.DeploymentID,
			Day:          x.Day,
			Seq:          x.Seq,
			MinTime:      x.MinTime,
			MaxTime:      x.MaxTime,
			RowCount:     x.RowCount,
			SizeBytes:    x.SizeBytes,
			Sha256:       [32]byte(x.Sha256),
			Location:     c.location(x.Location),
		}, nil, nil
	case v.NodeMetricsChunk != nil:
		x := v.NodeMetricsChunk
		if len(x.Sha256) != 32 {
			return nil, nil, errors.New("invalid metrics digest")
		}
		return &dm.NodeMetricsChunk{
			ID:        x.ID,
			NodeID:    x.NodeID,
			Day:       x.Day,
			Seq:       x.Seq,
			MinTime:   x.MinTime,
			MaxTime:   x.MaxTime,
			RowCount:  x.RowCount,
			SizeBytes: x.SizeBytes,
			Sha256:    [32]byte(x.Sha256),
			Location:  c.location(x.Location),
		}, nil, nil
	default:
		x, err := c.access(v)
		return x, nil, err
	}
}

func observed(v old.Maybe[time.Time]) int64 {
	if !v.Present {
		return 0
	}
	return v.Value.UnixMilli()
}

func (c *converter) location(v old.ChunkLocation) dm.ChunkLocation {
	x := dm.ChunkLocation{Local: v.Local}
	if v.Archive.Present {
		x.Archive = &dm.ChunkArchive{SettingsVersion: c.settingsVersion}
	}
	return x
}

func preparer(v old.Maybe[old.PreparerStatus]) *dm.PreparerStatus {
	if !v.Present {
		return nil
	}
	x := v.Value
	return &dm.PreparerStatus{Artifact: x.Artifact, Inputs: dm.InputsStatus(x.Inputs), Image: nonzero(dm.ImageStatus(x.Image.Value))}
}

func runner(v old.Maybe[old.RunnerStatus]) *dm.RunnerStatus {
	if !v.Present {
		return nil
	}
	x := v.Value
	return &dm.RunnerStatus{
		RunningPid:         optional(x.RunningPid),
		RunningArtifact:    x.RunningArtifact,
		Status:             dm.RunningStatus(x.Status),
		NumberOfRestarts:   x.NumberOfRestarts,
		LastRestartAt:      millis(x.LastRestartAt),
		NetworkDiagnostics: x.NetworkDiagnostics,
		ExitCode:           optional(x.ExitCode),
		CrashReason:        nonzero(dm.CrashReason(x.CrashReason)),
		Devices:            x.Devices,
	}
}

func address(x old.IpAddress) (dm.NodeReportedUnderlayAddress, error) {
	a := x.Addr()
	if a.Is4() {
		return dm.NodeReportedUnderlayAddress{IPv4Address: &dm.IPv4Address{Octets: a.As4()}}, nil
	}
	if a.Is6() {
		return dm.NodeReportedUnderlayAddress{IPv6Address: &dm.IPv6Address{Octets: a.As16()}}, nil
	}
	return dm.NodeReportedUnderlayAddress{}, errors.New("invalid node address")
}

func node(x *old.Node) (*dm.Node, error) {
	n := &dm.Node{
		ID:      x.ID,
		Invite:  optional(x.Invite),
		Profile: optional(x.Profile),
		Operator: dm.NodeOperator{
			Name:         x.Operator.Name,
			Worker:       slices.Contains(x.Operator.Roles, old.NodeRole_NODE_ROLE_SECONDARY),
			EnrolledTime: millis(x.Operator.EnrolledTime),
		},
	}
	switch x.Status {
	case 1:
		n.Status = dm.NodeLifecycleStatusEnrollmentRequested
	case 2:
		n.Status = dm.NodeLifecycleStatusEnrollmentCancelled
	case 4, 5, 7:
		n.Status = dm.NodeLifecycleStatusMemberActive
	case 6:
		n.Status = dm.NodeLifecycleStatusMemberDraining
	case 8:
		n.Status = dm.NodeLifecycleStatusMemberEvicted
	default:
		return nil, fmt.Errorf("node status %d", x.Status)
	}
	r := x.Reported
	addr, err := address(r.UnderlayAddress)
	if err != nil {
		return nil, err
	}
	n.Reported = dm.NodeReported{
		Identifier:      r.Identifier,
		UnderlayAddress: addr,
		WgPublicKey:     r.WgPublicKey,
		Architecture:    nonzero(dm.CpuArchitecture(r.Architecture.Value)),
	}
	for _, ip := range r.HostAddresses {
		a, err := address(ip)
		if err != nil {
			return nil, err
		}
		n.Reported.HostAddresses = append(n.Reported.HostAddresses, dm.NodeReportedHostAddresses(a))
	}
	if r.Capacity.Present {
		p := r.Capacity.Value
		capacity := &dm.NodeCapacity{CpuCount: p.CpuCount, MemoryBytes: p.MemoryBytes, DiskBytes: p.DiskBytes}
		for _, d := range p.Devices {
			capacity.Devices = append(capacity.Devices, dm.NodeDevice{ID: d.ID, Model: d.Model, Kind: dm.DeviceKind(d.Kind), MemoryBytes: optional(d.MemoryBytes)})
		}
		n.Reported.Capacity = capacity
	}
	if r.Agent.Present {
		a := r.Agent.Value
		if len(a.Sha256) != 32 {
			return nil, errors.New("invalid agent digest")
		}
		n.Reported.Agent = &dm.RunningRelease{Version: a.Version, Sha256: [32]byte(a.Sha256)}
	}
	// The former agent release doesn't identify the new worker and proxy binaries.
	return n, nil
}
