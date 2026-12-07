// A TCP or UDP port.
scalar Port@S1 = u32 {
    laws value {
        in_range@1 {
            assert self >= 1 && self <= 65535
        }
    }
}

// A count, version or sequence number, which starts at 1.
scalar PositiveU32@S2 = u32 {
    laws value {
        positive@1 {
            assert self >= 1
        }
    }
}

// A count, version or sequence number, which starts at 1.
scalar PositiveU64@S3 = u64 {
    laws value {
        positive@1 {
            assert self >= 1
        }
    }
}

// The number of a space, which fits 16 bits.
scalar SpaceNumber@S4 = u64 {
    laws value {
        fits_16_bits@1 {
            assert self <= 65535
        }
    }
}

// The id of a root that has one instance.
scalar SingletonId@S5 = u8 {
    laws value {
        one@1 {
            assert self == 1
        }
    }
}

// The name an operator gives an entity.
scalar Name@S6 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 64
        }
        trimmed@3 {
            prose "no leading or trailing white space"
        }
    }
}

// One component of a path: the key of a secret, a plain value, an asset or
// a directory.
scalar FileName@S7 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 255
        }
        not_a_dot_name@3 {
            forbid self in [".", ".."]
        }
        no_separator@4 {
            forbid self.contains("/") || self.contains("\\") || self.contains("\u0000")
        }
        trimmed@5 {
            prose "no leading or trailing white space"
        }
    }
}

// A DNS name.
scalar Hostname@S8 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 253
        }
        canonical@3 {
            prose "lower case labels of 1 to 63 letters, digits and inner hyphens, with no trailing dot"
        }
    }
}

scalar NonEmptyString@S9 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
    }
}

scalar NonEmptyBytes@S10 = bytes {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
    }
}

// A name with no limit on its length: of a space, of a node.
scalar Label@S11 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        trimmed@2 {
            prose "no leading or trailing white space"
        }
    }
}

// The name of a grant, a grant template or an argument of a template.
scalar Identifier@S12 = string {
    laws value {
        max_length@1 {
            assert self.len() <= 64
        }
        lower_snake@2 {
            assert self.matches("^[a-z][a-z0-9_]*$")
        }
    }
}

// The key of an environment variable.
scalar EnvKey@S13 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        trimmed@2 {
            prose "no leading or trailing white space"
        }
    }
}

// A path inside a container.
scalar ContainerPath@S14 = string {
    laws value {
        clean_absolute@1 {
            prose "a clean absolute path other than /, with no surrounding white space"
        }
    }
}

// A path on a node.
scalar HostPath@S15 = string {
    laws value {
        clean_absolute@1 {
            prose "a clean absolute path other than /, with no surrounding white space"
        }
    }
}

// A name or an address that an issued certificate holds beside the names of
// its deployment.
scalar IssuedName@S16 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 253
        }
        plain@3 {
            prose "no white space, no comma and no *"
        }
    }
}

// A hostname, or *. followed by one.
scalar DomainPattern@S17 = string {
    laws value {
        hostname_or_wildcard@1 {
            prose "a hostname as Hostname states it, or *. followed by one"
        }
    }
}
