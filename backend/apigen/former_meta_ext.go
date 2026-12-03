package apigen

// AdoptFormerMeta moves the meta a deployment record carried through
// v0.0.638, in its field 2, to the metadata the record carries now, and
// reports whether the record held one. A node's database written by v0.0.638
// holds such records in the assignments it cached. What is carried is what a
// node reads of a record: the version, the delete mark and the two times. The
// block of the write is left out, because the former meta states a sequence
// of the log as it was before it was written as blocks.
func (d *DeploymentRecord) AdoptFormerMeta() (bool, error) {
	var kept []byte
	found := false
	for b := d.unknownFields; len(b) > 0; {
		original := b
		rest, num, typ, err := ConsumeTag(b)
		if err != nil {
			return false, err
		}
		if num != 2 {
			if b, err = SkipFieldValue(rest, num, typ); err != nil {
				return false, err
			}
			kept = append(kept, original[:len(original)-len(b)]...)
			continue
		}
		var former []byte
		if b, former, err = ConsumeMessage(rest, typ); err != nil {
			return false, err
		}
		found = true
		for len(former) > 0 {
			var value int64
			if former, num, typ, err = ConsumeTag(former); err != nil {
				return false, err
			}
			switch num {
			case 1, 2, 5, 8:
				if former, value, err = ConsumeVarInt64(former, typ); err != nil {
					return false, err
				}
			default:
				if former, err = SkipFieldValue(former, num, typ); err != nil {
					return false, err
				}
			}
			switch num {
			case 1:
				d.Metadata.CreatedTime = value
			case 2:
				d.Metadata.Acceptance.Time = value
			case 5:
				d.Metadata.Authorship.Version = uint32(value)
			case 8:
				d.Deleted = value != 0
			}
		}
	}
	d.unknownFields = kept
	return found, nil
}
