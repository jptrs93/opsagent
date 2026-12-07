package apigen

// The refusals of a write as Go errors. A rule returns one of these, so the
// refusal carries its class and what the class names. Cause is the error
// the rule returned before the classes: its text is the text of the
// refusal, and errors.Is and errors.As find it.

// LawError is a law that a mutation breaks.
type LawError struct {
	Law   Law
	Paths []Path
	Cause error
}

// Breaks is the refusal of a mutation that breaks the law at the places.
func Breaks(l Law, cause error, at ...At) *LawError {
	paths := make([]Path, len(at))
	for i := range at {
		paths[i] = at[i].Path()
	}
	return &LawError{Law: l, Paths: paths, Cause: cause}
}

func (e *LawError) Error() string {
	if e.Cause != nil {
		return e.Cause.Error()
	}
	return "the write breaks the law " + e.Law.String()
}

func (e *LawError) Unwrap() error { return e.Cause }

// GroupError is a rule of the operation group that a write breaks.
type GroupError struct {
	Rule  GroupRule
	Cause error
}

func AgainstGroup(rule GroupRule, cause error) *GroupError {
	return &GroupError{Rule: rule, Cause: cause}
}

func (e *GroupError) Error() string {
	if e.Cause != nil {
		return e.Cause.Error()
	}
	return "the write breaks a rule of its operation group"
}

func (e *GroupError) Unwrap() error { return e.Cause }

// AccessError is a permission the author does not hold, or an entity that
// the write names or adds a reference to and that does not exist. Cause
// says which, and is not sent.
type AccessError struct {
	Verb  AuthzVerb
	Kind  AuthzEntityKind
	Paths []Path
	Cause error
}

// NoAccess is the refusal of a mutation whose author lacks the verb on the
// kind, or that names an entity which does not exist. at is the place of a
// reference the mutation adds, and none for the entity of the mutation.
func NoAccess(verb AuthzVerb, kind AuthzEntityKind, cause error, at ...At) *AccessError {
	paths := make([]Path, len(at))
	for i := range at {
		paths[i] = at[i].Path()
	}
	return &AccessError{Verb: verb, Kind: kind, Paths: paths, Cause: cause}
}

func (e *AccessError) Error() string {
	if e.Cause != nil {
		return e.Cause.Error()
	}
	return "access denied"
}

func (e *AccessError) Unwrap() error { return e.Cause }

// MalformedError is a request that is not an operation.
type MalformedError struct {
	Reason MalformedReason
	Paths  []Path
	Cause  error
}

func NotAnOperation(reason MalformedReason, cause error) *MalformedError {
	return &MalformedError{Reason: reason, Cause: cause}
}

func (e *MalformedError) Error() string {
	if e.Cause != nil {
		return e.Cause.Error()
	}
	return "the write is malformed"
}

func (e *MalformedError) Unwrap() error { return e.Cause }
