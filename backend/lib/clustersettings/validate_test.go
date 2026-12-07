package clustersettings

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func literal(s string) apigen.StringSetting {
	return apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{Literal: &s}}}
}

func flag(b bool) apigen.BoolSetting {
	return apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{Literal: &b}}}
}

func named(id uint64) *apigen.PlainValueRef {
	return &apigen.PlainValueRef{PlainValueID: id, Version: 1}
}

func validSettings() apigen.ClusterSettings {
	var s apigen.ClusterSettings
	s.HttpWeb.Enabled, s.HttpWeb.Listen = flag(true), literal(":8080")
	s.HttpsWeb.Enabled, s.HttpsWeb.Listen = flag(true), literal(":8443")
	s.Cluster.Listen = literal(":9443")
	return NormalizeSettings(s)
}

func TestARefusalOfTheSettingsStatesItsClassAndPlace(t *testing.T) {
	values := map[uint64]string{1: "maybe", 2: "true"}
	resolve := func(ref *apigen.PlainValueRef) (string, bool, error) {
		if ref.PlainValueID == 9 {
			return "", false, ErrNoPlainValue
		}
		value, ok := values[ref.PlainValueID]
		return value, ok, nil
	}
	for _, tc := range []struct {
		name   string
		change func(*apigen.ClusterSettings)
		law    apigen.Law
		at     []apigen.At
	}{
		{"no web listener", func(s *apigen.ClusterSettings) { s.HttpWeb.Enabled, s.HttpsWeb.Enabled = flag(false), flag(false) }, apigen.LawClusterSettingsAWebListenerEnabled, nil},
		{"a listen address with no port", func(s *apigen.ClusterSettings) { s.HttpsWeb.Listen = literal("localhost") }, apigen.LawClusterSettingsListenAddressesValid, []apigen.At{place(2, 2)}},
		{"no cluster address", func(s *apigen.ClusterSettings) { s.Cluster.Listen = literal(" ") }, apigen.LawClusterSettingsListenAddressesValid, []apigen.At{place(3, 1)}},
		{"one address for both web listeners", func(s *apigen.ClusterSettings) { s.HttpsWeb.Listen = literal(":8080") }, apigen.LawClusterSettingsWebListenersDiffer, nil},
		{"a flag from a value that is no flag", func(s *apigen.ClusterSettings) {
			s.Auth.RequirePasskey.Value.Value = apigen.BoolSettingValueValueOneof{PlainValueRef: named(1)}
		}, apigen.LawBoolSettingReferencedValueIsBool, []apigen.At{place(7, 2)}},
		{"a version that does not exist", func(s *apigen.ClusterSettings) {
			s.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: named(3)}
		}, apigen.LawPlainValueRefVersionExists, []apigen.At{place(5, 4).F(1).Alt(2)}},
	} {
		settings := validSettings()
		tc.change(&settings)
		_, _, err := Validate(&settings, resolve)
		for _, err := range []error{err, InvalidErr(err)} {
			var law *apigen.LawError
			if !errors.As(err, &law) || law.Law != tc.law || len(law.Paths) != len(tc.at) {
				t.Errorf("%s: refusal = %v, want the law %v at %d places", tc.name, err, tc.law, len(tc.at))
				continue
			}
			for i := range tc.at {
				if string(law.Paths[i].Encode()) != string(pathBytes(tc.at[i])) {
					t.Errorf("%s: path %d = %v, want %v", tc.name, i, law.Paths[i], tc.at[i].Path())
				}
			}
		}
	}

	settings := validSettings()
	settings.Auth.RequirePasskey.Value.Value = apigen.BoolSettingValueValueOneof{PlainValueRef: named(2)}
	if _, resolved, err := Validate(&settings, resolve); err != nil || !LiteralBool(resolved.Auth.RequirePasskey) {
		t.Errorf("a flag from a plain value that holds true = %v", err)
	}
	settings.Backup.S3Path.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: named(9)}
	_, _, err := Validate(&settings, resolve)
	for _, err := range []error{err, InvalidErr(err)} {
		var access *apigen.AccessError
		if !errors.As(err, &access) || access.Kind != apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE || len(access.Paths) != 1 ||
			string(access.Paths[0].Encode()) != string(pathBytes(place(5, 5).F(1).Alt(2).F(1))) {
			t.Errorf("a setting from a plain value that does not exist = %v, want no access at the id of the reference", err)
		}
	}
	if err := InvalidErr(errors.New("no certificate")); errors.As(err, new(*apigen.LawError)) || errors.As(err, new(*apigen.AccessError)) {
		t.Errorf("a refusal with no class = %v, want none given to it", err)
	}
}

func pathBytes(at apigen.At) []byte {
	p := at.Path()
	return p.Encode()
}
