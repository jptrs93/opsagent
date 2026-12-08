package apigen

import "unicode"

func (p *NodeProfile) checkValue(c *ValueCheck, at At) {
	lawLabel(c, at.F(2), p.Name)
	if p.Ssh.Present {
		p.Ssh.Value.checkValue(c, at.F(3))
	}
	if p.Sudo.Present {
		p.Sudo.Value.checkValue(c, at.F(4))
	}
}

func (s *SshServer) checkValue(c *ValueCheck, at At) {
	for i := range s.Access {
		s.Access[i].checkValue(c, at.F(3).I(i))
	}
	if s.Mode == SshKeysMode_SSH_KEYS_MODE_EXACT && !s.PasswordAuthentication && len(s.Access) == 0 {
		c.law(LawSshServerExactNeedsAWayIn, at)
	}
}

func (a *SshAccess) checkValue(c *ValueCheck, at At) {
	users := at.F(1)
	if len(a.Users) == 0 {
		c.law(LawSshAccessHasAUser, users)
	}
	checkAccountNames(c, users, a.Users, LawSshAccessUserIsAnAccountName, LawSshAccessUsersUnique)
	keys := at.F(2)
	if len(a.AuthorizedKeys) == 0 {
		c.law(LawSshAccessHasAKey, keys)
	}
	seen := map[string]bool{}
	for i := range a.AuthorizedKeys {
		k := &a.AuthorizedKeys[i]
		lawNonEmptyString(c, keys.I(i).F(1), k.Key)
		if !oneLine(k.Key) {
			c.law(LawSshAccessKeysOneLine, keys.I(i).F(1))
		}
		if !oneLine(k.Comment) {
			c.law(LawSshAccessKeysOneLine, keys.I(i).F(2))
		}
		if body := KeyBody(k.Key); body != "" {
			if seen[body] {
				c.law(LawSshAccessKeysUnique, keys.I(i).F(1))
			}
			seen[body] = true
		}
	}
}

func (s *Sudo) checkValue(c *ValueCheck, at At) {
	checkAccountNames(c, at.F(1), s.PasswordlessUsers, LawSudoUserIsAnAccountName, LawSudoUsersUnique)
}

func checkAccountNames(c *ValueCheck, at At, users []string, isName, unique Law) {
	seen := map[string]bool{}
	for i, user := range users {
		lawNonEmptyString(c, at.I(i), user)
		if user != "" && !IsAccountName(user) {
			c.law(isName, at.I(i))
		}
		if seen[user] {
			c.law(unique, at.I(i))
		}
		seen[user] = true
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
