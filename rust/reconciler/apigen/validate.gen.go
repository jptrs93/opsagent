// Forked from cleanproto output. Maintained locally for the reconciler.

package apigen

import (
	"fmt"
	"slices"
	"time"
	"unicode/utf8"
)

func (m *IPv4Address) Validate() error { return m.validate(make(map[any]bool)) }
func (m *IPv4Address) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if len(m.Octets) < 4 {
		return newValidationError([]string{"octets"}, "must be at least 4 bytes")
	}
	if len(m.Octets) > 4 {
		return newValidationError([]string{"octets"}, "must be at most 4 bytes")
	}
	return nil
}

func (m *IPv6Address) Validate() error { return m.validate(make(map[any]bool)) }
func (m *IPv6Address) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if len(m.Octets) < 16 {
		return newValidationError([]string{"octets"}, "must be at least 16 bytes")
	}
	if len(m.Octets) > 16 {
		return newValidationError([]string{"octets"}, "must be at most 16 bytes")
	}
	return nil
}

func (m *IpAddress) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Value.Validate(); err != nil {
		return wrapValidationError(err, "value")
	}
	{
		value := m.Value.Ipv4
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "ipv4")
			}
		}
		_ = value
	}
	{
		value := m.Value.Ipv6
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "ipv6")
			}
		}
		_ = value
	}
	return nil
}

func (m *IPv4Prefix) Validate() error { return m.validate(make(map[any]bool)) }
func (m *IPv4Prefix) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Address
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "address")
			}
		}
		_ = value
	}
	if !(m.PrefixLength <= 32) {
		return newValidationError([]string{"prefix_length"}, "must be at most 32")
	}
	return nil
}

func (m *IPv6Prefix) Validate() error { return m.validate(make(map[any]bool)) }
func (m *IPv6Prefix) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Address
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "address")
			}
		}
		_ = value
	}
	if !(m.PrefixLength <= 128) {
		return newValidationError([]string{"prefix_length"}, "must be at most 128")
	}
	return nil
}

func (m *SecretRef) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.Version >= 1) {
		return newValidationError([]string{"version"}, "must be at least 1")
	}
	return nil
}

func (m *PlainValueRef) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.Version >= 1) {
		return newValidationError([]string{"version"}, "must be at least 1")
	}
	return nil
}

func (m *AssetRef) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.Version >= 1) {
		return newValidationError([]string{"version"}, "must be at least 1")
	}
	return nil
}

func (m *ContainerSpec) Validate() error { return m.validate(make(map[any]bool)) }
func (m *ContainerSpec) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Source
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "source")
			}
		}
		_ = value
	}
	{
		value := &m.Runtime
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "runtime")
			}
		}
		_ = value
	}
	switch int32(m.UpgradeStrategy) {
	case 0, 1, 2:
	default:
		return newValidationError([]string{"upgrade_strategy"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.UpgradeStrategy)) {
		return newValidationError([]string{"upgrade_strategy"}, "must not be one of the disallowed values")
	}
	{
		v, present := m.ReadinessSignal.Value, m.ReadinessSignal.Present
		var value *ContainerReadinessSignal
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "readiness_signal")
			}
		}
		_ = value
	}
	return nil
}

func (m *ContainerSource) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Value.Validate(); err != nil {
		return wrapValidationError(err, "value")
	}
	{
		value := m.Value.NixImageBuild
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "nix_image_build")
			}
		}
		_ = value
	}
	{
		value := m.Value.RemoteImage
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "remote_image")
			}
		}
		_ = value
	}
	return nil
}

func (m *NixImageBuild) Validate() error { return m.validate(make(map[any]bool)) }
func (m *NixImageBuild) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *RemoteImage) Validate() error { return m.validate(make(map[any]bool)) }
func (m *RemoteImage) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *ContainerRuntime) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for k, v := range m.EnvVars {
		_ = k
		{
			if err := v.validate(seen); err != nil {
				return wrapValidationError(err, fmt.Sprintf("env_vars[%v]", k))
			}
		}
	}
	{
		value := &m.DefaultVolume
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "default_volume")
			}
		}
		_ = value
	}
	for i, item := range m.CrossDeploymentMounts {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("cross_deployment_mounts[%d]", i))
		}
	}
	for i, item := range m.Mounts {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("mounts[%d]", i))
		}
	}
	for i, item := range m.AssetMounts {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("asset_mounts[%d]", i))
		}
	}
	{
		v, present := m.DevShmSizeKb.Value, m.DevShmSizeKb.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"dev_shm_size_kb"}, "must be at least 1")
			}
		}
		_ = value
	}
	{
		v, present := m.FileDescriptorLimit.Value, m.FileDescriptorLimit.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"file_descriptor_limit"}, "must be at least 1")
			}
		}
		_ = value
	}
	{
		v, present := m.Resources.Value, m.Resources.Present
		var value *ContainerResources
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "resources")
			}
		}
		_ = value
	}
	return nil
}

func (m *ContainerResources) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.MemoryBytes.Value, m.MemoryBytes.Present
		var value *uint64
		if present {
			value = &v
		}
		_ = value
	}
	{
		v, present := m.CpuMillis.Value, m.CpuMillis.Present
		var value *uint32
		if present {
			value = &v
		}
		_ = value
	}
	{
		v, present := m.CpuLimitMillis.Value, m.CpuLimitMillis.Present
		var value *uint32
		if present {
			value = &v
		}
		_ = value
	}
	for i, item := range m.Devices {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("devices[%d]", i))
		}
	}
	return nil
}

func (m *DeviceRequest) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Kind) {
	case 0, 1:
	default:
		return newValidationError([]string{"kind"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Kind)) {
		return newValidationError([]string{"kind"}, "must not be one of the disallowed values")
	}
	if !(m.Count >= 1) {
		return newValidationError([]string{"count"}, "must be at least 1")
	}
	return nil
}

func (m *EnvVar) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Value.Validate(); err != nil {
		return wrapValidationError(err, "value")
	}
	{
		value := m.Value.Literal
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "literal")
			}
		}
		_ = value
	}
	{
		value := m.Value.Secret
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "secret")
			}
		}
		_ = value
	}
	{
		value := m.Value.PlainValue
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "plain_value")
			}
		}
		_ = value
	}
	{
		value := m.Value.Asset
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "asset")
			}
		}
		_ = value
	}
	{
		value := m.Value.Address
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "address")
			}
		}
		_ = value
	}
	return nil
}

func (m *LiteralEnv) Validate() error { return m.validate(make(map[any]bool)) }
func (m *LiteralEnv) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *SecretEnv) Validate() error { return m.validate(make(map[any]bool)) }
func (m *SecretEnv) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Secret
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "secret")
			}
		}
		_ = value
	}
	return nil
}

func (m *PlainValueEnv) Validate() error { return m.validate(make(map[any]bool)) }
func (m *PlainValueEnv) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.PlainValue
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "plain_value")
			}
		}
		_ = value
	}
	return nil
}

func (m *AssetEnv) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AssetEnv) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Asset
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "asset")
			}
		}
		_ = value
	}
	return nil
}

func (m *AddressEnv) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AddressEnv) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *DefaultVolumeMount) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *CrossDeploymentMount) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Permission) {
	case 0, 1, 2, 3:
	default:
		return newValidationError([]string{"permission"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Permission)) {
		return newValidationError([]string{"permission"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *HostMount) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Permission) {
	case 0, 1, 2, 3:
	default:
		return newValidationError([]string{"permission"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Permission)) {
		return newValidationError([]string{"permission"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *AssetMount) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Asset
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "asset")
			}
		}
		_ = value
	}
	switch int32(m.Permission) {
	case 0, 1, 2, 3:
	default:
		return newValidationError([]string{"permission"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Permission)) {
		return newValidationError([]string{"permission"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *ContainerReadinessSignal) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.TimeoutSeconds.Value, m.TimeoutSeconds.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"timeout_seconds"}, "must be at least 1")
			}
		}
		_ = value
	}
	return nil
}

func (m *AnyNode) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AnyNode) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *SpecificNode) Validate() error { return m.validate(make(map[any]bool)) }
func (m *SpecificNode) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *TlsPassthroughConfig) Validate() error { return m.validate(make(map[any]bool)) }
func (m *TlsPassthroughConfig) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.HostPort.Value, m.HostPort.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"host_port"}, "must be at least 1")
			}
			if !((*value) <= 65535) {
				return newValidationError([]string{"host_port"}, "must be at most 65535")
			}
		}
		_ = value
	}
	if !(m.ContainerPort >= 1) {
		return newValidationError([]string{"container_port"}, "must be at least 1")
	}
	if !(m.ContainerPort <= 65535) {
		return newValidationError([]string{"container_port"}, "must be at most 65535")
	}
	return nil
}

func (m *HttpsConfig) Validate() error { return m.validate(make(map[any]bool)) }
func (m *HttpsConfig) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.ContainerPort >= 1) {
		return newValidationError([]string{"container_port"}, "must be at least 1")
	}
	if !(m.ContainerPort <= 65535) {
		return newValidationError([]string{"container_port"}, "must be at most 65535")
	}
	switch int32(m.BackendProtocol) {
	case 0, 1, 2:
	default:
		return newValidationError([]string{"backend_protocol"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.BackendProtocol)) {
		return newValidationError([]string{"backend_protocol"}, "must not be one of the disallowed values")
	}
	{
		v, present := m.MaxRequestBodyBytes.Value, m.MaxRequestBodyBytes.Present
		var value *uint64
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"max_request_body_bytes"}, "must be at least 1")
			}
		}
		_ = value
	}
	{
		v, present := m.FlushIntervalMs.Value, m.FlushIntervalMs.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"flush_interval_ms"}, "must be at least 1")
			}
		}
		_ = value
	}
	{
		v, present := m.CertSource.Value, m.CertSource.Present
		var value *CertSource
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "cert_source")
			}
		}
		_ = value
	}
	return nil
}

func (m *CertSource) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Value.Validate(); err != nil {
		return wrapValidationError(err, "value")
	}
	{
		value := m.Value.Acme
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "acme")
			}
		}
		_ = value
	}
	{
		value := m.Value.Secret
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "secret")
			}
		}
		_ = value
	}
	return nil
}

func (m *AcmeCertSource) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AcmeCertSource) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Challenge) {
	case 0, 1, 2:
	default:
		return newValidationError([]string{"challenge"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Challenge)) {
		return newValidationError([]string{"challenge"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *SecretCertSource) Validate() error { return m.validate(make(map[any]bool)) }
func (m *SecretCertSource) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Secret
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "secret")
			}
		}
		_ = value
	}
	return nil
}

func (m *DedicatedNodesScheduling) Validate() error { return m.validate(make(map[any]bool)) }
func (m *DedicatedNodesScheduling) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if len(m.Nodes) < 1 {
		return newValidationError([]string{"nodes"}, "must contain at least 1 item")
	}
	if len(m.Nodes) > 1 {
		return newValidationError([]string{"nodes"}, "must contain at most 1 item")
	}
	return nil
}

func (m *InstanceStatus) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceStatus) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.UpdatedAt.Value, m.UpdatedAt.Present
		var value *time.Time
		if present {
			value = &v
		}
		if value == nil {
			return newValidationError([]string{"updated_at"}, "is required")
		}
		_ = value
	}
	{
		v, present := m.Preparer.Value, m.Preparer.Present
		var value *PreparerStatus
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "preparer")
			}
		}
		_ = value
	}
	{
		v, present := m.Runner.Value, m.Runner.Present
		var value *RunnerStatus
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "runner")
			}
		}
		_ = value
	}
	return nil
}

func (m *PreparerStatus) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Inputs) {
	case 0, 1, 2, 3:
	default:
		return newValidationError([]string{"inputs"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Inputs)) {
		return newValidationError([]string{"inputs"}, "must not be one of the disallowed values")
	}
	{
		v, present := m.Image.Value, m.Image.Present
		var value *ImageStatus
		if present {
			value = &v
		}
		if value != nil {
			switch int32((*value)) {
			case 0, 1, 2, 3, 4, 5:
			default:
				return newValidationError([]string{"image"}, "must be a defined enum value")
			}
			if slices.Contains([]int32{0}, int32((*value))) {
				return newValidationError([]string{"image"}, "must not be one of the disallowed values")
			}
		}
		_ = value
	}
	return nil
}

func (m *RunnerStatus) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.RunningPid.Value, m.RunningPid.Present
		var value *uint32
		if present {
			value = &v
		}
		if value != nil {
			if !((*value) >= 1) {
				return newValidationError([]string{"running_pid"}, "must be at least 1")
			}
		}
		_ = value
	}
	switch int32(m.Status) {
	case 0, 1, 2, 3, 4, 5:
	default:
		return newValidationError([]string{"status"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Status)) {
		return newValidationError([]string{"status"}, "must not be one of the disallowed values")
	}
	{
		v, present := m.LastRestartAt.Value, m.LastRestartAt.Present
		var value *time.Time
		if present {
			value = &v
		}
		_ = value
	}
	{
		v, present := m.ExitCode.Value, m.ExitCode.Present
		var value *int32
		if present {
			value = &v
		}
		_ = value
	}
	return nil
}

func (m *Secret) Validate() error { return m.validate(make(map[any]bool)) }
func (m *Secret) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Fs
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "fs")
			}
		}
		_ = value
	}
	{
		v, present := m.Sealed.Value, m.Sealed.Present
		var value *SealedSecret
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "sealed")
			}
		}
		_ = value
	}
	return nil
}

func (m *SecretFs) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if utf8.RuneCountInString(m.Key) < 1 {
		return newValidationError([]string{"key"}, "must be at least 1 character")
	}
	if utf8.RuneCountInString(m.Key) > 255 {
		return newValidationError([]string{"key"}, "must be at most 255 characters")
	}
	{
		v, present := m.DirectoryID.Value, m.DirectoryID.Present
		var value *uint64
		if present {
			value = &v
		}
		_ = value
	}
	return nil
}

func (m *SealedSecret) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.SmkVersion >= 1) {
		return newValidationError([]string{"smk_version"}, "must be at least 1")
	}
	if len(m.Ciphertext) < 1 {
		return newValidationError([]string{"ciphertext"}, "must be at least 1 byte")
	}
	if len(m.Nonce) < 1 {
		return newValidationError([]string{"nonce"}, "must be at least 1 byte")
	}
	return nil
}

func (m *EntityRef) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.EntityType) {
	case 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36:
	default:
		return newValidationError([]string{"entity_type"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.EntityType)) {
		return newValidationError([]string{"entity_type"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *LawIdentity) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *PathStep) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *Path) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Steps {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("steps[%d]", i))
		}
	}
	return nil
}

func (m *Violation) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Law
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "law")
			}
		}
		_ = value
	}
	for i, item := range m.Paths {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("paths[%d]", i))
		}
	}
	return nil
}

func (m *MutationViolations) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Violations {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("violations[%d]", i))
		}
	}
	return nil
}

func (m *MutationPaths) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Paths {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("paths[%d]", i))
		}
	}
	return nil
}

func (m *Malformed) Validate() error { return m.validate(make(map[any]bool)) }
func (m *Malformed) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.At {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("at[%d]", i))
		}
	}
	return nil
}

func (m *GroupRejection) Validate() error { return m.validate(make(map[any]bool)) }
func (m *GroupRejection) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Entities {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("entities[%d]", i))
		}
	}
	return nil
}

func (m *AccessRejection) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AccessRejection) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Items {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("items[%d]", i))
		}
	}
	return nil
}

func (m *AccessRejectionItem) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Paths {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("paths[%d]", i))
		}
	}
	return nil
}

func (m *Stale) Validate() error { return m.validate(make(map[any]bool)) }
func (m *Stale) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *LawViolations) Validate() error { return m.validate(make(map[any]bool)) }
func (m *LawViolations) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Mutations {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("mutations[%d]", i))
		}
	}
	return nil
}

func (m *NodeCapacity) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Devices {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("devices[%d]", i))
		}
	}
	return nil
}

func (m *NodeDevice) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.MemoryBytes.Value, m.MemoryBytes.Present
		var value *uint64
		if present {
			value = &v
		}
		_ = value
	}
	return nil
}

func (m *NodeReportedStatus) Validate() error { return m.validate(make(map[any]bool)) }
func (m *NodeReportedStatus) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.NodeVersion >= 1) {
		return newValidationError([]string{"node_version"}, "must be at least 1")
	}
	{
		v, present := m.Profile.Value, m.Profile.Present
		var value *AppliedProfile
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "profile")
			}
		}
		_ = value
	}
	for i, item := range m.Failures {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("failures[%d]", i))
		}
	}
	{
		v, present := m.Proxy.Value, m.Proxy.Present
		var value *ProxyStatus
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "proxy")
			}
		}
		_ = value
	}
	return nil
}

func (m *ReconcileFailure) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Part) {
	case 0, 1, 2, 3, 4:
	default:
		return newValidationError([]string{"part"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Part)) {
		return newValidationError([]string{"part"}, "must not be one of the disallowed values")
	}
	return nil
}

func (m *ProxyStatus) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.Preparer.Value, m.Preparer.Present
		var value *PreparerStatus
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "preparer")
			}
		}
		_ = value
	}
	{
		v, present := m.Runner.Value, m.Runner.Present
		var value *RunnerStatus
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "runner")
			}
		}
		_ = value
	}
	return nil
}

func (m *ProjectionDnsService) Validate() error { return m.validate(make(map[any]bool)) }
func (m *ProjectionDnsService) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Ordinals {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("ordinals[%d]", i))
		}
	}
	return nil
}

func (m *ProjectionDnsOrdinal) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *NetPolicyRule) Validate() error { return m.validate(make(map[any]bool)) }
func (m *NetPolicyRule) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Source
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "source")
			}
		}
		_ = value
	}
	{
		value := &m.Destination
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "destination")
			}
		}
		_ = value
	}
	for i, item := range m.Ports {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("ports[%d]", i))
		}
	}
	return nil
}

func (m *NetPolicyPeer) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *ProjectionPeer) Validate() error { return m.validate(make(map[any]bool)) }
func (m *ProjectionPeer) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.IngressPublish {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("ingress_publish[%d]", i))
		}
	}
	return nil
}

func (m *IngressPublish) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *ProjectionRoute) Validate() error { return m.validate(make(map[any]bool)) }
func (m *ProjectionRoute) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *WorkerLocalNetState) Validate() error { return m.validate(make(map[any]bool)) }
func (m *WorkerLocalNetState) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.DnsServices {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("dns_services[%d]", i))
		}
	}
	for i, item := range m.Ingress {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("ingress[%d]", i))
		}
	}
	for i, item := range m.AcmeChallenges {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("acme_challenges[%d]", i))
		}
	}
	return nil
}

func (m *AcmeHttpChallenge) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *DnsService) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Endpoints {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("endpoints[%d]", i))
		}
	}
	return nil
}

func (m *Endpoint) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *NetIngress) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.TlsPassthrough.Value, m.TlsPassthrough.Present
		var value *TlsPassthroughNetIngress
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "tls_passthrough")
			}
		}
		_ = value
	}
	{
		v, present := m.Https.Value, m.Https.Present
		var value *HttpsNetIngress
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "https")
			}
		}
		_ = value
	}
	return nil
}

func (m *HttpsNetIngress) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Backends {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("backends[%d]", i))
		}
	}
	return nil
}

func (m *CertBundle) Validate() error { return m.validate(make(map[any]bool)) }
func (m *CertBundle) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Certs {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("certs[%d]", i))
		}
	}
	return nil
}

func (m *CertBundleEntry) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *TlsPassthroughNetIngress) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	for i, item := range m.Backends {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("backends[%d]", i))
		}
	}
	return nil
}

func (m *IngressBackend) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *NetPortMatch) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	switch int32(m.Protocol) {
	case 0, 1, 2:
	default:
		return newValidationError([]string{"protocol"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Protocol)) {
		return newValidationError([]string{"protocol"}, "must not be one of the disallowed values")
	}
	{
		value := &m.Range
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "range")
			}
		}
		_ = value
	}
	return nil
}

func (m *PortRange) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.Start >= 1) {
		return newValidationError([]string{"start"}, "must be at least 1")
	}
	if !(m.Start <= 65535) {
		return newValidationError([]string{"start"}, "must be at most 65535")
	}
	if !(m.End >= 1) {
		return newValidationError([]string{"end"}, "must be at least 1")
	}
	if !(m.End <= 65535) {
		return newValidationError([]string{"end"}, "must be at most 65535")
	}
	return nil
}

func (m *AppliedProfile) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *InstanceSession) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSession) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if !(m.ServiceAccountID >= 1) {
		return newValidationError([]string{"service_account_id"}, "must be at least 1")
	}
	if !(m.InstanceID >= 1) {
		return newValidationError([]string{"instance_id"}, "must be at least 1")
	}
	if !(m.NodeID >= 1) {
		return newValidationError([]string{"node_id"}, "must be at least 1")
	}
	if len(m.SecretHash) < 32 {
		return newValidationError([]string{"secret_hash"}, "must be at least 32 bytes")
	}
	if len(m.SecretHash) > 32 {
		return newValidationError([]string{"secret_hash"}, "must be at most 32 bytes")
	}
	return nil
}

func (m *InstanceSessionReply) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSessionReply) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Result.Validate(); err != nil {
		return wrapValidationError(err, "result")
	}
	{
		value := m.Result.Session
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "session")
			}
		}
		_ = value
	}
	{
		value := m.Result.Error
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "error")
			}
		}
		_ = value
	}
	return nil
}

func (m *InstanceSessionGranted) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSessionGranted) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *InstanceSessionError) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSessionError) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if err := m.Kind.Validate(); err != nil {
		return wrapValidationError(err, "kind")
	}
	{
		value := m.Kind.Temporary
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "temporary")
			}
		}
		_ = value
	}
	{
		value := m.Kind.Refused
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "refused")
			}
		}
		_ = value
	}
	return nil
}

func (m *InstanceSessionTemporary) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSessionTemporary) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *InstanceSessionRefused) Validate() error { return m.validate(make(map[any]bool)) }
func (m *InstanceSessionRefused) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *AcmeIssuanceAttempt) Validate() error { return m.validate(make(map[any]bool)) }
func (m *AcmeIssuanceAttempt) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if utf8.RuneCountInString(m.Hostname) < 1 {
		return newValidationError([]string{"hostname"}, "must be at least 1 character")
	}
	if utf8.RuneCountInString(m.Hostname) > 253 {
		return newValidationError([]string{"hostname"}, "must be at most 253 characters")
	}
	if !(m.Attempt >= 1) {
		return newValidationError([]string{"attempt"}, "must be at least 1")
	}
	switch int32(m.Method) {
	case 0, 1, 2:
	default:
		return newValidationError([]string{"method"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.Method)) {
		return newValidationError([]string{"method"}, "must not be one of the disallowed values")
	}
	if len(m.AnsweringNodes) < 1 {
		return newValidationError([]string{"answering_nodes"}, "must contain at least 1 item")
	}
	switch int32(m.State) {
	case 0, 1, 2, 3, 4, 5:
	default:
		return newValidationError([]string{"state"}, "must be a defined enum value")
	}
	if slices.Contains([]int32{0}, int32(m.State)) {
		return newValidationError([]string{"state"}, "must not be one of the disallowed values")
	}
	{
		v, present := m.Challenge.Value, m.Challenge.Present
		var value *AcmeChallengeAnswer
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "challenge")
			}
		}
		_ = value
	}
	{
		v, present := m.Certificate.Value, m.Certificate.Present
		var value *AcmeIssuedCertificate
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "certificate")
			}
		}
		_ = value
	}
	{
		v, present := m.Failure.Value, m.Failure.Present
		var value *AcmeIssuanceFailure
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "failure")
			}
		}
		_ = value
	}
	for i, item := range m.ReadyReports {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("ready_reports[%d]", i))
		}
	}
	return nil
}

func (m *AcmeChallengeAnswer) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	if utf8.RuneCountInString(m.Token) < 1 {
		return newValidationError([]string{"token"}, "must be at least 1 character")
	}
	if utf8.RuneCountInString(m.KeyAuthorization) < 1 {
		return newValidationError([]string{"key_authorization"}, "must be at least 1 character")
	}
	return nil
}

func (m *AcmeIssuedCertificate) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		value := &m.Secret
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "secret")
			}
		}
		_ = value
	}
	return nil
}

func (m *AcmeIssuanceFailure) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *AcmeChallengeReadyReport) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *NetApplied) Validate() error { return m.validate(make(map[any]bool)) }
func (m *NetApplied) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	return nil
}

func (m *NodeFacts) Validate() error { return m.validate(make(map[any]bool)) }
func (m *NodeFacts) validate(seen map[any]bool) error {
	if m == nil {
		return newValidationError(nil, "message is nil")
	}
	if seen[m] {
		return newValidationError(nil, "cyclic message graph cannot be encoded")
	}
	seen[m] = true
	defer delete(seen, m)
	{
		v, present := m.UnderlayAddress.Value, m.UnderlayAddress.Present
		var value *IpAddress
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "underlay_address")
			}
		}
		_ = value
	}
	for i, item := range m.HostAddresses {
		_ = i
		if err := item.validate(seen); err != nil {
			return wrapValidationError(err, fmt.Sprintf("host_addresses[%d]", i))
		}
	}
	{
		v, present := m.Architecture.Value, m.Architecture.Present
		var value *CpuArchitecture
		if present {
			value = &v
		}
		_ = value
	}
	{
		v, present := m.Capacity.Value, m.Capacity.Present
		var value *NodeCapacity
		if present {
			value = &v
		}
		if value != nil {
			if err := value.validate(seen); err != nil {
				return wrapValidationError(err, "capacity")
			}
		}
		_ = value
	}
	return nil
}
