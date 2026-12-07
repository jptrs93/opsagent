package apigen

// The fields of an entity that no viewer receives are the sealed value of a
// secret, the credentials of a user and the hash of a token. An author that
// updates such an entity states it without them, and the engine carries
// them from the entity it holds.

// ClearHidden clears the fields of the entity that no viewer receives. It
// reports whether the type of the entity has such a field.
func (e *CoreEntity) ClearHidden() bool {
	switch v := &e.Value; {
	case v.Secret != nil:
		v.Secret.Sealed = Maybe[SealedSecret]{}
	case v.User != nil:
		v.User.Authentication = UserAuthentication{}
		v.User.PasswordHash = Maybe[string]{}
	case v.AgentSession != nil:
		if v.AgentSession.Token.Present {
			v.AgentSession.Token.Value.Hash = Maybe[[]byte]{}
		}
	case v.UserSession != nil:
		v.UserSession.TokenHash = Maybe[[]byte]{}
	case v.UserInvite != nil:
		v.UserInvite.TokenHash = Maybe[[]byte]{}
	case v.UserRecovery != nil:
		v.UserRecovery.TokenHash = Maybe[[]byte]{}
	case v.NodeInvite != nil:
		v.NodeInvite.TokenHash = Maybe[[]byte]{}
	case v.AgentSessionInvite != nil:
		v.AgentSessionInvite.TokenHash = Maybe[[]byte]{}
	default:
		return false
	}
	return true
}

// CarryHidden gives the entity the fields that no viewer receives as from
// holds them. from is an entity of the same type.
func (e *CoreEntity) CarryHidden(from *CoreEntity) {
	switch v, f := &e.Value, &from.Value; {
	case v.Secret != nil:
		v.Secret.Sealed = f.Secret.Sealed
	case v.User != nil:
		v.User.Authentication = f.User.Authentication
		v.User.PasswordHash = f.User.PasswordHash
	case v.AgentSession != nil:
		if v.AgentSession.Token.Present && f.AgentSession.Token.Present {
			v.AgentSession.Token.Value.Hash = f.AgentSession.Token.Value.Hash
		}
	case v.UserSession != nil:
		v.UserSession.TokenHash = f.UserSession.TokenHash
	case v.UserInvite != nil:
		v.UserInvite.TokenHash = f.UserInvite.TokenHash
	case v.UserRecovery != nil:
		v.UserRecovery.TokenHash = f.UserRecovery.TokenHash
	case v.NodeInvite != nil:
		v.NodeInvite.TokenHash = f.NodeInvite.TokenHash
	case v.AgentSessionInvite != nil:
		v.AgentSessionInvite.TokenHash = f.AgentSessionInvite.TokenHash
	}
}

// StatesHidden reports whether the entity states a field that no viewer
// receives.
func (e *CoreEntity) StatesHidden() bool {
	stated := e.EncodeUnchecked()
	viewed, err := DecodeCoreEntity(stated)
	if err != nil {
		return false
	}
	viewed.ClearHidden()
	return string(viewed.EncodeUnchecked()) != string(stated)
}
