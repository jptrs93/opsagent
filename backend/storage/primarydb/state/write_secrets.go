package state

import (
	"context"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	// ErrSecretValueShape refuses a write of the group of secret values that
	// is not one secret with a stated value and the deployments updated with
	// it.
	ErrSecretValueShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_SECRET_VALUE_SHAPE, errors.New("the write is not a secret that states its value, with updates of deployments after an update of it"))
	// ErrSecretPlacementShape refuses a write of the group of secret
	// placement that is not updates of secrets that state no value.
	ErrSecretPlacementShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_SECRET_PLACEMENT_SHAPE, errors.New("the write is not updates of secrets that state no value"))
)

// SecretResealer seals again, for the secret to, the value that sealed
// holds for the secret from. It answers ErrSecretsLocked while the secrets
// are locked.
type SecretResealer func(sealed apigen.SealedSecret, from, to uint64) (apigen.SealedSecret, error)

// SetSecretResealer gives the engine what seals the value of a secret again
// for the clone a move makes of it.
func (s *Engine) SetSecretResealer(reseal SecretResealer) { s.resealSecret.Store(&reseal) }

// secretValue is the pathway of the operation group of secret values: a
// create or an update of one secret that states its value, and after an
// update any number of updates of deployments, which can pin the value
// version the write makes. The state holds a secret with its sealed value
// and never with the value an author states, so the pathway seals the value
// once the secret has its id and writes the secret with the sealed value
// alone. Everything else is the pathway of entity writes: the permissions of
// the author, the version before each mutation, and the laws of the state
// the write would leave.
func (s *Engine) secretValue(op Operation) (pathway, error) {
	changes, err := s.shape(op.Mutations, func(t apigen.CoreEntityType, k apigen.MutationKind) bool {
		return t == secretT && (k == pq.Create || k == pq.Update) || t == deploymentT && k == pq.Update
	}, ErrSecretValueShape)
	if err != nil {
		return nil, err
	}
	first := changes[0]
	if first.Type != secretT || first.Kind == pq.Create && len(changes) > 1 {
		return nil, first.refuse(ErrSecretValueShape)
	}
	if stated := first.After.Value.Secret; len(stated.Value) == 0 || stated.Sealed.Present {
		return nil, first.refuse(ErrSecretValueShape)
	}
	for _, c := range changes[1:] {
		if c.Type != deploymentT {
			return nil, c.refuse(ErrSecretValueShape)
		}
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		return s.writeEntities(ctx, q, b, op.Author, changes, forms{identified: func(*View, []*Change) error {
			seal := s.sealSecret.Load()
			if seal == nil {
				return first.refuse(ErrSecretsLocked)
			}
			secret := first.After.Value.Secret
			sealed, unlocked := (*seal)(first.ID, secret.Value)
			if !unlocked {
				return first.refuse(ErrSecretsLocked)
			}
			clear(secret.Value)
			secret.Value, secret.Sealed = nil, apigen.Some(sealed)
			return nil
		}})
	}, nil
}

// secretPlacement is the pathway of the operation group of secret
// placement: updates of secrets that state no value. An author never holds
// the sealed value of a secret, so it states the secret without it, and the
// pathway gives each stated secret the sealed value the state holds. What
// is left to change is the key and the directory of the secret, which the
// pathway of entity writes checks.
func (s *Engine) secretPlacement(op Operation) (pathway, error) {
	changes, err := s.shape(op.Mutations, func(t apigen.CoreEntityType, k apigen.MutationKind) bool {
		return t == secretT && k == pq.Update
	}, ErrSecretPlacementShape)
	if err != nil {
		return nil, err
	}
	for _, c := range changes {
		if stated := c.After.Value.Secret; len(stated.Value) > 0 || stated.Sealed.Present {
			return nil, c.refuse(ErrSecretPlacementShape)
		}
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		return s.writeEntities(ctx, q, b, op.Author, changes, forms{read: func(*View, []*Change) error {
			for _, c := range changes {
				if c.Before != nil {
					c.After.Value.Secret.Sealed = c.Before.Value.Secret.Sealed
				}
			}
			return nil
		}})
	}, nil
}
