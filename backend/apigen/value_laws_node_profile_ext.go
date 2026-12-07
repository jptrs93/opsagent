package apigen

import "unicode"

func (p *NodeProfile) checkValue(c *ValueCheck, at At) {
	lawLabel(c, at.F(2), p.Name)
	if p.Ssh.Present {
		p.Ssh.Value.checkValue(c, at.F(3))
	}
}

func (s *SshServer) checkValue(c *ValueCheck, at At) {
	accounts := at.F(3)
	seen := map[string]bool{}
	for i := range s.Accounts {
		a := &s.Accounts[i]
		a.checkValue(c, accounts.I(i))
		if seen[a.User] {
			c.law(LawSshServerAccountsUnique, accounts.I(i).F(1))
		}
		seen[a.User] = true
	}
	if s.Mode == SshKeysMode_SSH_KEYS_MODE_EXACT && !s.PasswordAuthentication && len(s.Accounts) == 0 {
		c.law(LawSshServerExactNeedsAWayIn, at)
	}
}

func (a *SshAccount) checkValue(c *ValueCheck, at At) {
	lawNonEmptyString(c, at.F(1), a.User)
	if a.User != "" && !IsAccountName(a.User) {
		c.law(LawSshAccountUserIsAnAccountName, at.F(1))
	}
	keys := at.F(2)
	if len(a.AuthorizedKeys) == 0 {
		c.law(LawSshAccountHasAKey, keys)
	}
	seen := map[string]bool{}
	for i := range a.AuthorizedKeys {
		k := &a.AuthorizedKeys[i]
		lawNonEmptyString(c, keys.I(i).F(1), k.Key)
		if !oneLine(k.Key) {
			c.law(LawSshAccountKeysOneLine, keys.I(i).F(1))
		}
		if !oneLine(k.Comment) {
			c.law(LawSshAccountKeysOneLine, keys.I(i).F(2))
		}
		if body := KeyBody(k.Key); body != "" {
			if seen[body] {
				c.law(LawSshAccountKeysUnique, keys.I(i).F(1))
			}
			seen[body] = true
		}
	}
}

// IsAccountName reports whether name is a POSIX account name: a lowercase
// letter or an underscore, then lowercase letters, digits, underscores or
// hyphens, at most 32 in all. It is also a file name.
func IsAccountName(name string) bool {
	if name == "" || len(name) > 32 {
		return false
	}
	for i, r := range name {
		switch {
		case r >= 'a' && r <= 'z', r == '_':
		case i > 0 && (r >= '0' && r <= '9' || r == '-'):
		default:
			return false
		}
	}
	return true
}

func oneLine(s string) bool {
	for _, r := range s {
		if unicode.IsControl(r) {
			return false
		}
	}
	return true
}

// KeyBody is the type and the key of an OpenSSH public key line, without the
// comment, which tells two keys apart.
func KeyBody(line string) string {
	var fields []string
	start := -1
	for i, r := range line + " " {
		if r == ' ' || r == '\t' {
			if start >= 0 {
				fields = append(fields, line[start:i])
				start = -1
			}
			if len(fields) == 2 {
				break
			}
			continue
		}
		if start < 0 {
			start = i
		}
	}
	switch len(fields) {
	case 0:
		return ""
	case 1:
		return fields[0]
	}
	return fields[0] + " " + fields[1]
}
