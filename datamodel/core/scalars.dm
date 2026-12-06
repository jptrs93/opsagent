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
