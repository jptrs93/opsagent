package migrate

import (
	"errors"
	"net"
	"net/netip"
	"strconv"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
)

func listener(s old.StringSetting) (dm.ListenAddress, error) {
	var l dm.ListenAddress
	host, port, err := net.SplitHostPort(clustersettings.LiteralString(s))
	if err != nil {
		return l, errors.New("invalid listener")
	}
	n, err := strconv.ParseUint(port, 10, 16)
	if err != nil {
		return l, err
	}
	l.Port = uint32(n)
	if host == "" {
		l.Address.AnyAddress = &dm.AnyAddress{}
		return l, nil
	}
	ip, err := netip.ParseAddr(host)
	if err != nil {
		return l, errors.New("listener must bind an IP address")
	}
	if ip.Is4() {
		l.Address.IPv4Address = &dm.IPv4Address{Octets: ip.As4()}
	} else {
		l.Address.IPv6Address = &dm.IPv6Address{Octets: ip.As16()}
	}
	return l, nil
}

func (c *converter) stringSetting(s old.StringSetting) dm.StringSetting {
	v := s.Value.Value
	x := dm.StringSetting{Value: dm.StringSettingValue{String: v.Literal}}
	if v.PlainValueRef != nil {
		r := c.plain(*v.PlainValueRef)
		x.Value.PlainValueRef = &r
	}
	return x
}

func (c *converter) boolSetting(s old.BoolSetting) dm.BoolSetting {
	v := s.Value.Value
	x := dm.BoolSetting{Value: dm.BoolSettingValue{Bool: v.Literal}}
	if v.PlainValueRef != nil {
		r := c.plain(*v.PlainValueRef)
		x.Value.PlainValueRef = &r
	}
	return x
}

func (c *converter) optionalSecret(s old.Maybe[old.SecretRef]) *dm.SecretRef {
	if !s.Present {
		return nil
	}
	r := c.secret(s.Value)
	return &r
}

func (c *converter) settings(x *old.SystemConfig) (*dm.SystemConfig, error) {
	if len(x.NetworkUlaPrefix) != 6 {
		return nil, errors.New("invalid network prefix")
	}
	s, r, err := clustersettings.Validate(&x.Settings, func(ref *old.PlainValueRef) (string, bool, error) {
		p := c.pins[identity{dm.TypePlainValue, ref.PlainValueID}]
		if p == nil || ref.Version == 0 || int(ref.Version) > len(p.plain) {
			return "", false, nil
		}
		return p.plain[ref.Version-1], true, nil
	})
	if err != nil {
		return nil, err
	}
	out := &dm.SystemConfig{ID: uint8(x.ID), NetworkUlaPrefix: [6]byte(x.NetworkUlaPrefix), CustodySuite: dm.CustodySuiteStandard}
	cfg := &out.Settings
	forever := dm.Retention{Keep: dm.RetentionKeep{Forever: &dm.Forever{}}}
	cfg.Retention = dm.RetentionPolicy{Configuration: forever, Instances: forever, Statuses: forever, Logs: forever, Metrics: forever}
	cfg.Repo.GithubToken = c.optionalSecret(s.Repo.GithubToken)
	cfg.Auth.RequirePasskey = c.boolSetting(s.Auth.RequirePasskey)
	h := &dm.SelfHosted{KeepLocalCopy: c.boolSetting(s.LargeAssets.KeepLocalCopy)}
	cfg.Host.SelfHosted = h
	h.Cluster.Listen, err = listener(r.Cluster.Listen)
	if err != nil {
		return nil, err
	}
	h.Public.Hostnames = c.stringSetting(s.HttpsWeb.AcmeHosts)
	enabled := clustersettings.LiteralBool
	if enabled(r.HttpsWeb.Enabled) {
		h.Public.Listen, err = listener(r.HttpsWeb.Listen)
		switch {
		case s.HttpsWeb.TlsCertPem.Present:
			h.Public.Tls.CertificateSecret = &dm.CertificateSecret{Bundle: c.secret(s.HttpsWeb.TlsCertPem.Value)}
		case enabled(r.HttpsWeb.TlsSelfManaged):
			h.Public.Tls.LocalCa = &dm.LocalCa{}
		default:
			h.Public.Tls.Acme = &dm.Acme{Email: c.stringSetting(s.HttpsWeb.AcmeEmail)}
		}
	} else {
		h.Public.Listen, err = listener(r.HttpWeb.Listen)
		h.Public.Tls.PlainHttp = &dm.PlainHttp{}
	}
	if err != nil {
		return nil, err
	}
	a := s.LargeAssets
	str := c.stringSetting
	if enabled(r.Backup.Enabled) {
		b := s.Backup
		h.Backup.BackupOn = &dm.BackupOn{
			Target: dm.S3Target{
				AccessKeyID:     str(b.S3AccessKeyID),
				SecretAccessKey: c.optionalSecret(b.S3SecretAccessKey),
				Bucket:          str(b.S3Bucket),
				Path:            str(b.S3Path),
				Region:          str(b.S3Region),
				Endpoint:        str(b.S3Endpoint),
			},
			AssetsPath:  str(a.S3Path),
			ArchivePath: str(s.Archive.S3Path),
		}
	} else {
		h.Backup.BackupOff = &dm.BackupOff{}
	}
	if enabled(r.LargeAssets.UseSeparateS3) {
		cfg.Assets.S3Target = &dm.S3Target{
			AccessKeyID:     str(a.S3AccessKeyID),
			SecretAccessKey: c.optionalSecret(a.S3SecretAccessKey),
			Bucket:          str(a.S3Bucket),
			Path:            str(a.S3Path),
			Region:          str(a.S3Region),
			Endpoint:        str(a.S3Endpoint),
		}
	} else {
		cfg.Assets.HostStore = &dm.HostStore{}
	}
	if enabled(r.Archive.Enabled) {
		cfg.Archive.ArchiveOn = &dm.ArchiveOn{Store: dm.ArchiveOnStore{HostStore: &dm.HostStore{}}}
	} else {
		cfg.Archive.ArchiveOff = &dm.ArchiveOff{}
	}
	return out, nil
}
