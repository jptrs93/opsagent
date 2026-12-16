/// A TCP or UDP port.
scalar Port@S1 = u32 {
    laws value {
        in_range@1 {
            assert self >= 1 && self <= 65535
        }
    }
}

/// A count, version or sequence number, which starts at 1.
scalar PositiveU32@S2 = u32 {
    laws value {
        positive@1 {
            assert self >= 1
        }
    }
}

/// A count, version or sequence number, which starts at 1.
scalar PositiveU64@S3 = u64 {
    laws value {
        positive@1 {
            assert self >= 1
        }
    }
}

/// The number of a space, which fits 16 bits.
scalar SpaceNumber@S4 = u64 {
    laws value {
        fits_16_bits@1 {
            assert self <= 65535
        }
    }
}

/// The id of a root that has one instance.
scalar SingletonId@S5 = u8 {
    laws value {
        one@1 {
            assert self == 1
        }
    }
}

/// A display name. Its length counts Unicode scalar values.
scalar Name@S6 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 64
        }
        trimmed@3 {
            prose "The value has no leading or trailing white space."
        }
    }
}

/// One component of a path: the key of a secret, a plain value, an asset or
/// a directory.
scalar FileName@S7 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            prose "The UTF-8 encoding of the file name is at most 255 bytes."
        }
        not_a_dot_name@3 {
            forbid self in [".", ".."]
        }
        no_separator@4 {
            forbid self.contains("/") || self.contains("\\") || self.contains("\u0000")
        }
        trimmed@5 {
            prose "The value has no leading or trailing white space."
        }
    }
}

/// A DNS name.
scalar Hostname@S8 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        max_length@2 {
            assert self.len() <= 253
        }
        canonical@3 {
            prose "The value is lower case labels of 1 to 63 letters, digits and inner hyphens, with no trailing dot."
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

/// A display label for a space, node, account, profile or invite.
scalar Label@S11 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        trimmed@2 {
            prose "The value has no leading or trailing white space."
        }
    }
}

/// The name of a grant, a grant template or an argument of a template.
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

/// The key of an environment variable.
scalar EnvKey@S13 = string {
    laws value {
        not_empty@1 {
            assert self.len() >= 1
        }
        trimmed@2 {
            prose "The value has no leading or trailing white space."
        }
    }
}

/// A path inside a container.
scalar ContainerPath@S14 = string {
    laws value {
        clean_absolute@1 {
            prose "The value is a clean absolute path other than /, with no surrounding white space."
        }
    }
}

/// A path on a node.
scalar HostPath@S15 = string {
    laws value {
        clean_absolute@1 {
            prose "The value is a clean absolute path other than /, with no surrounding white space."
        }
    }
}

/// A hostname, or *. followed by one.
scalar DomainPattern@S16 = string {
    laws value {
        hostname_or_wildcard@1 {
            prose "The value is a hostname as Hostname states it, or *. followed by one."
        }
    }
}

/// The output of a flake to build, as a selector within the flake.
scalar NixTarget@S17 = string {
    laws value {
        local_selector@1 {
            prose "The value starts with .# and has no surrounding white space."
        }
    }
}

/// A full Git commit hash.
scalar NixCommit@S18 = string {
    laws value {
        full_hash@1 {
            assert self.matches("^[0-9a-fA-F]{40}$")
        }
    }
}

/// Keep the spelling supplied by the user. For DNS and uniqueness, lowercase
/// ASCII letters and replace each run of hyphens and underscores with one hyphen.
scalar DeploymentName@S19 = string {
    laws value {
        spelling@1 {
            assert self.matches("^[A-Za-z0-9]([A-Za-z0-9_-]{0,61}[A-Za-z0-9])?$")
        }
    }
}
