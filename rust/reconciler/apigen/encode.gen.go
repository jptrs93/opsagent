// Forked from cleanproto output. Maintained locally for the reconciler.

package apigen

func (m IPv4Address) IsZero() bool {
	return len(m.Octets) == 0 &&
		len(m.unknownFields) == 0
}

func (m IPv6Address) IsZero() bool {
	return len(m.Octets) == 0 &&
		len(m.unknownFields) == 0
}

func (m IpAddress) IsZero() bool {
	return (m.Value.Ipv4 == nil && m.Value.Ipv6 == nil) &&
		len(m.unknownFields) == 0
}

func (m IpPrefix) IsZero() bool {
	return (m.Value.Ipv4 == nil && m.Value.Ipv6 == nil) &&
		len(m.unknownFields) == 0
}

func (m SecretRef) IsZero() bool {
	return m.SecretID == 0 &&
		m.Version == 0 &&
		len(m.unknownFields) == 0
}

func (m PlainValueRef) IsZero() bool {
	return m.PlainValueID == 0 &&
		m.Version == 0 &&
		len(m.unknownFields) == 0
}

func (m AssetRef) IsZero() bool {
	return m.AssetID == 0 &&
		m.Version == 0 &&
		len(m.unknownFields) == 0
}

func (m Deployment) IsZero() bool {
	return m.ID == 0 &&
		m.Name == "" &&
		m.SpaceID == 0 &&
		m.Spec.IsZero() &&
		m.Scheduling.IsZero() &&
		m.VolumeID.IsZero() &&
		len(m.unknownFields) == 0
}

func (m DeploymentSpec) IsZero() bool {
	return m.Workload.IsZero() &&
		m.Networking.IsZero() &&
		m.ServiceAccount.IsZero() &&
		len(m.unknownFields) == 0
}

func (m Workload) IsZero() bool {
	return (m.Value.Container == nil) &&
		len(m.unknownFields) == 0
}

func (m ContainerSource) IsZero() bool {
	return (m.Value.NixImageBuild == nil && m.Value.RemoteImage == nil) &&
		len(m.unknownFields) == 0
}

func (m ContainerRuntime) IsZero() bool {
	return m.User == "" &&
		len(m.EnvVars) == 0 &&
		len(m.OverrideCommand) == 0 &&
		m.OverrideWorkingDir == "" &&
		m.DefaultVolume.IsZero() &&
		len(m.CrossDeploymentMounts) == 0 &&
		len(m.Mounts) == 0 &&
		len(m.AssetMounts) == 0 &&
		m.DevShmSizeKb.IsZero() &&
		m.FileDescriptorLimit.IsZero() &&
		m.Resources.IsZero() &&
		len(m.unknownFields) == 0
}

func (m DefaultVolumeMount) IsZero() bool {
	return m.ContainerPath == "" &&
		m.Disabled == false &&
		len(m.unknownFields) == 0
}

func (m NetworkingConfig) IsZero() bool {
	return m.Mode == 0 &&
		len(m.PortForwarding) == 0 &&
		len(m.Ingress) == 0 &&
		len(m.unknownFields) == 0
}

func (m IngressConfig) IsZero() bool {
	return (m.Value.TlsPassthrough == nil && m.Value.Https == nil) &&
		len(m.unknownFields) == 0
}

func (m Scheduling) IsZero() bool {
	return m.Running == false &&
		m.Placement.IsZero() &&
		m.RestartGeneration == 0 &&
		len(m.unknownFields) == 0
}

func (m Placement) IsZero() bool {
	return (m.Value.DedicatedNodes == nil) &&
		len(m.unknownFields) == 0
}

func (m Instance) IsZero() bool {
	return m.ID == 0 &&
		m.NodeID == 0 &&
		m.InstanceOrdinal == 0 &&
		m.State == 0 &&
		m.Deployment.IsZero() &&
		m.PendingResource == 0 &&
		m.Ending == 0 &&
		len(m.unknownFields) == 0
}

func (m DeploymentRef) IsZero() bool {
	return m.DeploymentID == 0 &&
		m.Version == 0 &&
		len(m.unknownFields) == 0
}

func (m InstanceStatus) IsZero() bool {
	return m.InstanceID == 0 &&
		m.UpdatedAt.IsZero() &&
		m.Preparer.IsZero() &&
		m.Runner.IsZero() &&
		len(m.unknownFields) == 0
}

func (m *PreparerStatus) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Artifact, 2)
	b = AppendInt32Field(b, int32(m.Inputs), 3)
	{
		if m.Image.Present {
			v := m.Image.Value
			value := &v
			if value != nil {
				b = AppendInt32Elem(b, int32(*value), 4)
			}
		}
	}
	return append(b, m.unknownFields...)
}

func (m *RunnerStatus) encodeUnchecked() []byte {
	var b []byte
	{
		if m.RunningPid.Present {
			v := m.RunningPid.Value
			value := &v
			b = AppendUint32FieldOpt(b, value, 2)
		}
	}
	b = AppendStringField(b, m.RunningArtifact, 3)
	b = AppendInt32Field(b, int32(m.Status), 4)
	b = AppendUint32Field(b, m.NumberOfRestarts, 5)
	{
		if m.LastRestartAt.Present {
			v := m.LastRestartAt.Value
			value := &v
			if value != nil {
				b = AppendInt64FromTimeElem(b, *value, 6)
			}
		}
	}
	{
		if m.ExitCode.Present {
			v := m.ExitCode.Value
			value := &v
			b = AppendInt32FieldOpt(b, value, 8)
		}
	}
	b = AppendInt32Field(b, int32(m.CrashReason), 9)
	b = AppendRepeated(b, m.Devices, AppendFieldDecorator(AppendStringElem, 10))
	return append(b, m.unknownFields...)
}

func (m DeploymentRecord) IsZero() bool {
	return m.Deployment.IsZero() &&
		m.Metadata.IsZero() &&
		m.Deleted == false &&
		len(m.unknownFields) == 0
}

func (m Secret) IsZero() bool {
	return m.ID == 0 && len(m.Value) == 0
}

func (m WriteRequest) IsZero() bool {
	return len(m.Mutations) == 0 &&
		m.OperationGroupID == 0 &&
		len(m.unknownFields) == 0
}

func (m LawIdentity) IsZero() bool {
	return m.Module == 0 &&
		m.Level == 0 &&
		m.Owner == 0 &&
		m.OwnerN == 0 &&
		m.Kind == 0 &&
		m.N == 0 &&
		len(m.unknownFields) == 0
}

func (m OperationRejection) IsZero() bool {
	return (m.Value.Malformed == nil && m.Value.Group == nil && m.Value.Access == nil && m.Value.Stale == nil && m.Value.Laws == nil) &&
		len(m.unknownFields) == 0
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *NodeReportedStatus) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *NodeReportedStatus) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *NodeReportedStatus) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.NodeID, 1)
	b = AppendUint32Field(b, m.NodeVersion, 2)
	{
		if m.Profile.Present {
			v := m.Profile.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 3, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	if m.Failures != (ReconcileFailures{}) {
		b = AppendTag(b, 4, BytesType)
		b = AppendBytes(b, m.Failures.encodeUnchecked())
	}
	{
		if m.Proxy.Present {
			v := m.Proxy.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 5, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	if m.RuntimeVersions != (RuntimeVersions{}) {
		b = AppendTag(b, 6, BytesType)
		b = AppendBytes(b, m.RuntimeVersions.encodeUnchecked())
	}
	b = AppendStringField(b, m.NvidiaDriverVersion, 7)
	b = AppendStringField(b, m.NvidiaContainerToolkitVersion, 8)
	return append(b, m.unknownFields...)
}

func (m *ReconcileFailures) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.Release, 1)
	b = AppendUint32Field(b, m.Proxy, 2)
	b = AppendUint32Field(b, m.ProfileSsh, 3)
	b = AppendUint32Field(b, m.ProfileSudo, 4)
	b = AppendUint32Field(b, m.Dependencies, 5)
	return b
}

func (m *RuntimeVersions) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Containerd, 1)
	b = AppendStringField(b, m.Runc, 2)
	return b
}

func (m *ProxyStatus) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Version, 1)
	{
		if m.Preparer.Present {
			v := m.Preparer.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 2, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	{
		if m.Runner.Present {
			v := m.Runner.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 3, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	return append(b, m.unknownFields...)
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *ProjectionDnsService) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *ProjectionDnsService) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *ProjectionDnsService) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Name, 1)
	b = AppendUint64Field(b, m.SpaceID, 2)
	b = AppendUint64Field(b, m.DeploymentID, 3)
	for _, item := range m.Ordinals {
		b = AppendTag(b, 4, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeProjectionDnsService(b []byte) (*ProjectionDnsService, error) {
	return mergeProjectionDnsService(b, nil)
}

func mergeProjectionDnsService(b []byte, m *ProjectionDnsService) (*ProjectionDnsService, error) {
	if m == nil {
		m = new(ProjectionDnsService)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Name, err = ConsumeString(b, typ)
		case 2:
			b, m.SpaceID, err = ConsumeVarUint64(b, typ)
		case 3:
			b, m.DeploymentID, err = ConsumeVarUint64(b, typ)
		case 4:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *ProjectionDnsOrdinal
				item, err = DecodeProjectionDnsOrdinal(msgBytes)
				if err == nil {
					m.Ordinals = append(m.Ordinals, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *ProjectionDnsOrdinal) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.Ordinal, 1)
	return append(b, m.unknownFields...)
}

func DecodeProjectionDnsOrdinal(b []byte) (*ProjectionDnsOrdinal, error) {
	return mergeProjectionDnsOrdinal(b, nil)
}

func mergeProjectionDnsOrdinal(b []byte, m *ProjectionDnsOrdinal) (*ProjectionDnsOrdinal, error) {
	if m == nil {
		m = new(ProjectionDnsOrdinal)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Ordinal, err = ConsumeVarUint32(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *NetPolicyRule) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *NetPolicyRule) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *NetPolicyRule) encodeUnchecked() []byte {
	var b []byte
	{
		value := &m.Source
		if value != nil {
			b = AppendTag(b, 1, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	{
		value := &m.Destination
		if value != nil {
			b = AppendTag(b, 2, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	for _, item := range m.Ports {
		b = AppendTag(b, 3, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeNetPolicyRule(b []byte) (*NetPolicyRule, error) {
	return mergeNetPolicyRule(b, nil)
}

func mergeNetPolicyRule(b []byte, m *NetPolicyRule) (*NetPolicyRule, error) {
	if m == nil {
		m = new(NetPolicyRule)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			var value *NetPolicyPeer
			value = &m.Source
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *NetPolicyPeer
				item, err = mergeNetPolicyPeer(msgBytes, value)
				if err == nil {
					value = item
				}
			}
			if err == nil {
				m.Source = *value
			}
		case 2:
			var value *NetPolicyPeer
			value = &m.Destination
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *NetPolicyPeer
				item, err = mergeNetPolicyPeer(msgBytes, value)
				if err == nil {
					value = item
				}
			}
			if err == nil {
				m.Destination = *value
			}
		case 3:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *NetPortMatch
				item, err = DecodeNetPortMatch(msgBytes)
				if err == nil {
					m.Ports = append(m.Ports, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m NetPolicyPeer) IsZero() bool {
	return m.SpaceID == 0 &&
		m.DeploymentID == 0 && m.InstanceID == 0 && m.Ordinal == 0 &&
		len(m.unknownFields) == 0
}

func (m *NetPolicyPeer) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.SpaceID, 1)
	b = AppendUint64Field(b, m.DeploymentID, 2)
	b = AppendUint64Field(b, m.InstanceID, 3)
	b = AppendUint32Field(b, m.Ordinal, 4)
	return append(b, m.unknownFields...)
}

func mergeNetPolicyPeer(b []byte, m *NetPolicyPeer) (*NetPolicyPeer, error) {
	if m == nil {
		m = new(NetPolicyPeer)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.SpaceID, err = ConsumeVarUint64(b, typ)
		case 2:
			b, m.DeploymentID, err = ConsumeVarUint64(b, typ)
		case 3:
			b, m.InstanceID, err = ConsumeVarUint64(b, typ)
		case 4:
			b, m.Ordinal, err = ConsumeVarUint32(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *ProjectionPeer) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *ProjectionPeer) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *ProjectionPeer) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.NodeID, 1)
	b = AppendStringField(b, m.UnderlayAddress, 2)
	b = AppendBytesField(b, m.WgPublicKey[:], 3)
	b = AppendUint32Field(b, m.WgListenPort, 4)
	for _, item := range m.IngressPublish {
		b = AppendTag(b, 5, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeProjectionPeer(b []byte) (*ProjectionPeer, error) {
	return mergeProjectionPeer(b, nil)
}

func mergeProjectionPeer(b []byte, m *ProjectionPeer) (*ProjectionPeer, error) {
	if m == nil {
		m = new(ProjectionPeer)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.NodeID, err = ConsumeVarUint64(b, typ)
		case 2:
			b, m.UnderlayAddress, err = ConsumeString(b, typ)
		case 3:
			var key []byte
			b, key, err = ConsumeBytes(b, typ)
			if err == nil && len(key) != len(m.WgPublicKey) {
				err = errParse
			}
			copy(m.WgPublicKey[:], key)
		case 4:
			b, m.WgListenPort, err = ConsumeVarUint32(b, typ)
		case 5:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *IngressPublish
				item, err = DecodeIngressPublish(msgBytes)
				if err == nil {
					m.IngressPublish = append(m.IngressPublish, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *IngressPublish) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Address, 1)
	b = AppendUint32Field(b, m.Port, 2)
	return append(b, m.unknownFields...)
}

func DecodeIngressPublish(b []byte) (*IngressPublish, error) {
	return mergeIngressPublish(b, nil)
}

func mergeIngressPublish(b []byte, m *IngressPublish) (*IngressPublish, error) {
	if m == nil {
		m = new(IngressPublish)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Address, err = ConsumeString(b, typ)
		case 2:
			b, m.Port, err = ConsumeVarUint32(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *ProjectionRoute) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *ProjectionRoute) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *ProjectionRoute) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.HostingNodeID, 1)
	b = AppendUint32Field(b, m.Ordinal, 2)
	b = AppendBoolField(b, m.Serving, 3)
	return append(b, m.unknownFields...)
}

func DecodeProjectionRoute(b []byte) (*ProjectionRoute, error) {
	return mergeProjectionRoute(b, nil)
}

func mergeProjectionRoute(b []byte, m *ProjectionRoute) (*ProjectionRoute, error) {
	if m == nil {
		m = new(ProjectionRoute)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.HostingNodeID, err = ConsumeVarUint64(b, typ)
		case 2:
			b, m.Ordinal, err = ConsumeVarUint32(b, typ)
		case 3:
			b, m.Serving, err = ConsumeBool(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *WorkerLocalNetState) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *WorkerLocalNetState) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *WorkerLocalNetState) encodeUnchecked() []byte {
	var b []byte
	b = AppendInt64Field(b, m.Seq, 1)
	b = AppendBytesField(b, m.UlaPrefix, 2)
	b = AppendStringField(b, m.NodeIdentifier, 3)
	for _, item := range m.DnsServices {
		b = AppendTag(b, 4, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	b = AppendRepeated(b, m.UpstreamResolvers, AppendFieldDecorator(AppendStringElem, 5))
	for _, item := range m.Ingress {
		b = AppendTag(b, 6, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	for _, item := range m.AcmeChallenges {
		b = AppendTag(b, 7, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeWorkerLocalNetState(b []byte) (*WorkerLocalNetState, error) {
	return mergeWorkerLocalNetState(b, nil)
}

func mergeWorkerLocalNetState(b []byte, m *WorkerLocalNetState) (*WorkerLocalNetState, error) {
	if m == nil {
		m = new(WorkerLocalNetState)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Seq, err = ConsumeVarInt64(b, typ)
		case 2:
			b, m.UlaPrefix, err = ConsumeBytesCopy(b, typ)
		case 3:
			b, m.NodeIdentifier, err = ConsumeString(b, typ)
		case 4:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *DnsService
				item, err = DecodeDnsService(msgBytes)
				if err == nil {
					m.DnsServices = append(m.DnsServices, *item)
				}
			}
		case 5:
			var item string
			b, item, err = ConsumeRepeatedElement(b, typ, ConsumeString)
			if err == nil {
				m.UpstreamResolvers = append(m.UpstreamResolvers, item)
			}
		case 6:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *NetIngress
				item, err = DecodeNetIngress(msgBytes)
				if err == nil {
					m.Ingress = append(m.Ingress, *item)
				}
			}
		case 7:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *AcmeHttpChallenge
				item, err = DecodeAcmeHttpChallenge(msgBytes)
				if err == nil {
					m.AcmeChallenges = append(m.AcmeChallenges, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *AcmeHttpChallenge) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Token, 1)
	b = AppendStringField(b, m.KeyAuthorization, 2)
	b = AppendStringField(b, m.Hostname, 3)
	b = AppendInt32Field(b, int32(m.Method), 4)
	return append(b, m.unknownFields...)
}

func DecodeAcmeHttpChallenge(b []byte) (*AcmeHttpChallenge, error) {
	return mergeAcmeHttpChallenge(b, nil)
}

func mergeAcmeHttpChallenge(b []byte, m *AcmeHttpChallenge) (*AcmeHttpChallenge, error) {
	if m == nil {
		m = new(AcmeHttpChallenge)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Token, err = ConsumeString(b, typ)
		case 2:
			b, m.KeyAuthorization, err = ConsumeString(b, typ)
		case 3:
			b, m.Hostname, err = ConsumeString(b, typ)
		case 4:
			var raw int32
			b, raw, err = ConsumeVarInt32(b, typ)
			if err == nil {
				m.Method = AcmeChallenge(raw)
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *DnsService) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Name, 1)
	b = AppendStringField(b, m.Environment, 2)
	for _, item := range m.Endpoints {
		b = AppendTag(b, 3, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeDnsService(b []byte) (*DnsService, error) {
	return mergeDnsService(b, nil)
}

func mergeDnsService(b []byte, m *DnsService) (*DnsService, error) {
	if m == nil {
		m = new(DnsService)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Name, err = ConsumeString(b, typ)
		case 2:
			b, m.Environment, err = ConsumeString(b, typ)
		case 3:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *Endpoint
				item, err = DecodeEndpoint(msgBytes)
				if err == nil {
					m.Endpoints = append(m.Endpoints, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *Endpoint) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.Ordinal, 1)
	b = AppendStringField(b, m.Address, 2)
	b = AppendInt32Field(b, int32(m.State), 4)
	return append(b, m.unknownFields...)
}

func DecodeEndpoint(b []byte) (*Endpoint, error) {
	return mergeEndpoint(b, nil)
}

func mergeEndpoint(b []byte, m *Endpoint) (*Endpoint, error) {
	if m == nil {
		m = new(Endpoint)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Ordinal, err = ConsumeVarUint32(b, typ)
		case 2:
			b, m.Address, err = ConsumeString(b, typ)
		case 4:
			var raw int32
			b, raw, err = ConsumeVarInt32(b, typ)
			if err == nil {
				m.State = EndpointState(raw)
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *NetIngress) encodeUnchecked() []byte {
	var b []byte
	b = AppendInt32Field(b, int32(m.Kind), 1)
	b = AppendStringField(b, m.Hostname, 2)
	{
		if m.TlsPassthrough.Present {
			v := m.TlsPassthrough.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 3, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	{
		if m.Https.Present {
			v := m.Https.Value
			value := &v
			if value != nil {
				b = AppendTag(b, 4, BytesType)
				b = AppendBytes(b, value.encodeUnchecked())
			}
		}
	}
	return append(b, m.unknownFields...)
}

func DecodeNetIngress(b []byte) (*NetIngress, error) {
	return mergeNetIngress(b, nil)
}

func mergeNetIngress(b []byte, m *NetIngress) (*NetIngress, error) {
	if m == nil {
		m = new(NetIngress)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			var raw int32
			b, raw, err = ConsumeVarInt32(b, typ)
			if err == nil {
				m.Kind = IngressKind(raw)
			}
		case 2:
			b, m.Hostname, err = ConsumeString(b, typ)
		case 3:
			var value *TlsPassthroughNetIngress
			if m.TlsPassthrough.Present {
				v := m.TlsPassthrough.Value
				value = &v
			}
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *TlsPassthroughNetIngress
				item, err = mergeTlsPassthroughNetIngress(msgBytes, value)
				if err == nil {
					value = item
				}
			}
			if err == nil {
				m.TlsPassthrough = Maybe[TlsPassthroughNetIngress]{Value: *value, Present: true}
			}
		case 4:
			var value *HttpsNetIngress
			if m.Https.Present {
				v := m.Https.Value
				value = &v
			}
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *HttpsNetIngress
				item, err = mergeHttpsNetIngress(msgBytes, value)
				if err == nil {
					value = item
				}
			}
			if err == nil {
				m.Https = Maybe[HttpsNetIngress]{Value: *value, Present: true}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *HttpsNetIngress) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.PathPrefix, 1)
	b = AppendBoolField(b, m.StripPrefix, 2)
	b = AppendInt32Field(b, int32(m.BackendProtocol), 3)
	b = AppendUint64Field(b, m.MaxRequestBodyBytes, 4)
	b = AppendUint32Field(b, m.FlushIntervalMs, 5)
	b = AppendStringField(b, m.CertID, 6)
	for _, item := range m.Backends {
		b = AppendTag(b, 7, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func mergeHttpsNetIngress(b []byte, m *HttpsNetIngress) (*HttpsNetIngress, error) {
	if m == nil {
		m = new(HttpsNetIngress)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.PathPrefix, err = ConsumeString(b, typ)
		case 2:
			b, m.StripPrefix, err = ConsumeBool(b, typ)
		case 3:
			var raw int32
			b, raw, err = ConsumeVarInt32(b, typ)
			if err == nil {
				m.BackendProtocol = HttpBackendProtocol(raw)
			}
		case 4:
			b, m.MaxRequestBodyBytes, err = ConsumeVarUint64(b, typ)
		case 5:
			b, m.FlushIntervalMs, err = ConsumeVarUint32(b, typ)
		case 6:
			b, m.CertID, err = ConsumeString(b, typ)
		case 7:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *IngressBackend
				item, err = DecodeIngressBackend(msgBytes)
				if err == nil {
					m.Backends = append(m.Backends, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *CertBundle) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *CertBundle) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *CertBundle) encodeUnchecked() []byte {
	var b []byte
	b = AppendInt64Field(b, m.Seq, 1)
	for _, item := range m.Certs {
		b = AppendTag(b, 2, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func DecodeCertBundle(b []byte) (*CertBundle, error) {
	return mergeCertBundle(b, nil)
}

func mergeCertBundle(b []byte, m *CertBundle) (*CertBundle, error) {
	if m == nil {
		m = new(CertBundle)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Seq, err = ConsumeVarInt64(b, typ)
		case 2:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *CertBundleEntry
				item, err = DecodeCertBundleEntry(msgBytes)
				if err == nil {
					m.Certs = append(m.Certs, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *CertBundleEntry) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.CertID, 1)
	b = AppendBytesField(b, m.Pem, 2)
	return append(b, m.unknownFields...)
}

func DecodeCertBundleEntry(b []byte) (*CertBundleEntry, error) {
	return mergeCertBundleEntry(b, nil)
}

func mergeCertBundleEntry(b []byte, m *CertBundleEntry) (*CertBundleEntry, error) {
	if m == nil {
		m = new(CertBundleEntry)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.CertID, err = ConsumeString(b, typ)
		case 2:
			b, m.Pem, err = ConsumeBytesCopy(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *TlsPassthroughNetIngress) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.HostPort, 1)
	for _, item := range m.Backends {
		b = AppendTag(b, 2, BytesType)
		b = AppendBytes(b, item.encodeUnchecked())
	}
	return append(b, m.unknownFields...)
}

func mergeTlsPassthroughNetIngress(b []byte, m *TlsPassthroughNetIngress) (*TlsPassthroughNetIngress, error) {
	if m == nil {
		m = new(TlsPassthroughNetIngress)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.HostPort, err = ConsumeVarUint32(b, typ)
		case 2:
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *IngressBackend
				item, err = DecodeIngressBackend(msgBytes)
				if err == nil {
					m.Backends = append(m.Backends, *item)
				}
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *IngressBackend) encodeUnchecked() []byte {
	var b []byte
	b = AppendStringField(b, m.Address, 1)
	b = AppendUint32Field(b, m.Port, 2)
	return append(b, m.unknownFields...)
}

func DecodeIngressBackend(b []byte) (*IngressBackend, error) {
	return mergeIngressBackend(b, nil)
}

func mergeIngressBackend(b []byte, m *IngressBackend) (*IngressBackend, error) {
	if m == nil {
		m = new(IngressBackend)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Address, err = ConsumeString(b, typ)
		case 2:
			b, m.Port, err = ConsumeVarUint32(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m *NetPortMatch) encodeUnchecked() []byte {
	var b []byte
	b = AppendInt32Field(b, int32(m.Protocol), 1)
	{
		value := &m.Range
		if value != nil {
			b = AppendTag(b, 2, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	return append(b, m.unknownFields...)
}

func DecodeNetPortMatch(b []byte) (*NetPortMatch, error) {
	return mergeNetPortMatch(b, nil)
}

func mergeNetPortMatch(b []byte, m *NetPortMatch) (*NetPortMatch, error) {
	if m == nil {
		m = new(NetPortMatch)
	}
	var num Number
	var typ Type
	var err error
	var msgBytes []byte
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			var raw int32
			b, raw, err = ConsumeVarInt32(b, typ)
			if err == nil {
				m.Protocol = NetProtocol(raw)
			}
		case 2:
			var value *PortRange
			value = &m.Range
			b, msgBytes, err = ConsumeMessage(b, typ)
			if err == nil {
				var item *PortRange
				item, err = mergePortRange(msgBytes, value)
				if err == nil {
					value = item
				}
			}
			if err == nil {
				m.Range = *value
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m PortRange) IsZero() bool {
	return m.Start == 0 &&
		m.End == 0 &&
		len(m.unknownFields) == 0
}

func (m *PortRange) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.Start, 1)
	b = AppendUint32Field(b, m.End, 2)
	return append(b, m.unknownFields...)
}

func mergePortRange(b []byte, m *PortRange) (*PortRange, error) {
	if m == nil {
		m = new(PortRange)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.Start, err = ConsumeVarUint32(b, typ)
		case 2:
			b, m.End, err = ConsumeVarUint32(b, typ)
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

func (m NodeProfile) IsZero() bool {
	return m.ID == 0 &&
		m.Name == "" &&
		m.Ssh.IsZero() &&
		m.Sudo.IsZero() &&
		len(m.unknownFields) == 0
}

func (m *AppliedProfile) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.ProfileID, 1)
	b = AppendUint64Field(b, m.Version, 2)
	b = AppendRepeated(b, m.MissingAccounts, AppendFieldDecorator(AppendStringElem, 3))
	return append(b, m.unknownFields...)
}

func (m InstanceSession) IsZero() bool {
	return m.ID == 0 &&
		m.ServiceAccount == (ServiceAccountRef{}) &&
		m.InstanceID == 0 &&
		m.NodeID == 0 &&
		len(m.SecretHash) == 0 && len(m.SigningPublicKey) == 0 &&
		len(m.unknownFields) == 0
}

func DecodeInstanceSessionRequest(b []byte) (*InstanceSessionRequest, error) {
	return mergeInstanceSessionRequest(b, nil)
}

func mergeInstanceSessionRequest(b []byte, m *InstanceSessionRequest) (*InstanceSessionRequest, error) {
	if m == nil {
		m = new(InstanceSessionRequest)
	}
	var num Number
	var typ Type
	var err error
	for len(b) > 0 {
		original := b
		b, num, typ, err = ConsumeTag(b)
		if err != nil {
			return nil, err
		}
		switch num {
		case 1:
			b, m.SecretSha256, err = ConsumeBytesCopy(b, typ)
		case 2:
			b, m.SigningPublicKey, err = ConsumeBytesCopy(b, typ)
			if err == nil && len(m.SigningPublicKey) != 32 {
				return nil, newValidationError([]string{"signing_public_key"}, "expected 32 bytes")
			}
		default:
			b, err = SkipFieldValue(b, num, typ)
			if err == nil {
				m.unknownFields = append(m.unknownFields, original[:len(original)-len(b)]...)
			}
		}
		if err != nil {
			return nil, err
		}
	}
	return m, nil
}

// Encode panics if validation fails. Use EncodeChecked for untrusted values.
func (m *InstanceSessionReply) Encode() []byte {
	b, err := m.EncodeChecked()
	if err != nil {
		panic(err)
	}
	return b
}

func (m *InstanceSessionReply) EncodeChecked() ([]byte, error) {
	if err := m.Validate(); err != nil {
		return nil, err
	}
	return m.encodeUnchecked(), nil
}

func (m *InstanceSessionReply) encodeUnchecked() []byte {
	var b []byte
	{
		value := m.Result.Session
		if value != nil {
			b = AppendTag(b, 1, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	{
		value := m.Result.Error
		if value != nil {
			b = AppendTag(b, 2, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	return append(b, m.unknownFields...)
}

func (m *InstanceSessionGranted) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint64Field(b, m.SessionID, 1)
	b = AppendUint32Field(b, m.RenewAfterSeconds, 2)
	b = AppendStringField(b, m.ApiOrigin, 3)
	b = AppendStringField(b, m.ApiCaPem, 4)
	b = AppendBytesField(b, m.Tenant, 5)
	// ServiceAccountRef.account selects SpaceServiceAccount.id at 1 or
	// ClusterServiceAccount.id at 2.
	arm := Number(1)
	if m.ServiceAccount.Kind == "cluster" {
		arm = 2
	}
	ref := AppendBytesField(nil, AppendUint64Field(nil, m.ServiceAccount.ID, arm), 1)
	b = AppendBytesField(b, ref, 6)
	return append(b, m.unknownFields...)
}

func (m *InstanceSessionError) encodeUnchecked() []byte {
	var b []byte
	{
		value := m.Kind.Temporary
		if value != nil {
			b = AppendTag(b, 1, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	{
		value := m.Kind.Refused
		if value != nil {
			b = AppendTag(b, 2, BytesType)
			b = AppendBytes(b, value.encodeUnchecked())
		}
	}
	b = AppendStringField(b, m.Message, 3)
	return append(b, m.unknownFields...)
}

func (m *InstanceSessionTemporary) encodeUnchecked() []byte {
	var b []byte
	b = AppendUint32Field(b, m.RetryAfterSeconds, 1)
	return append(b, m.unknownFields...)
}

func (m *InstanceSessionRefused) encodeUnchecked() []byte {
	var b []byte
	return append(b, m.unknownFields...)
}

func (m AcmeIssuanceAttempt) IsZero() bool {
	return m.ID == 0 &&
		m.Hostname == "" &&
		m.Attempt == 0 &&
		m.Method == 0 &&
		m.Initiator == 0 &&
		len(m.AnsweringNodes) == 0 &&
		m.State == 0 &&
		m.Challenge.IsZero() &&
		m.Certificate.IsZero() &&
		m.Failure.IsZero() &&
		len(m.ReadyReports) == 0 &&
		len(m.unknownFields) == 0
}

func (m MutationHeader) IsZero() bool {
	return m.EntityType == 0 &&
		m.Kind == 0 &&
		m.EntityID == 0 &&
		m.Version == 0 &&
		m.SourceID == 0 &&
		len(m.unknownFields) == 0
}

func (m MutationBody) IsZero() bool {
	return m.Payload.IsZero() &&
		len(m.unknownFields) == 0
}

func (m WriteMetadata) IsZero() bool {
	return m.Acceptance.IsZero() &&
		m.Authorship.IsZero() &&
		m.CreatedTime == 0 &&
		len(m.unknownFields) == 0
}

func (m WriteAcceptance) IsZero() bool {
	return m.BlockSeq == 0 &&
		m.WriteSeq == 0 &&
		m.Time == 0 &&
		len(m.unknownFields) == 0
}

func (m WriteAuthorship) IsZero() bool {
	return m.Author == 0 &&
		m.Version == 0 &&
		m.Time == 0 &&
		m.AuthorKind == 0 &&
		m.Session.IsZero() &&
		len(m.unknownFields) == 0
}
