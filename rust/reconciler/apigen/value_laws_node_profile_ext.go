package apigen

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
