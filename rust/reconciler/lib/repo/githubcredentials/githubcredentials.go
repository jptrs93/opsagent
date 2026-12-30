// Package githubcredentials binds a fetch to the assignment that requested it.
package githubcredentials

import "context"

type Assignment struct {
	InstanceID   uint64
	DeploymentID uint64
	Version      uint32
}

type assignmentKey struct{}

func ForAssignment(ctx context.Context, a Assignment) context.Context {
	return context.WithValue(ctx, assignmentKey{}, a)
}

func FromContext(ctx context.Context) (Assignment, bool) {
	a, ok := ctx.Value(assignmentKey{}).(Assignment)
	return a, ok
}

type Provider interface {
	CheckSource(ctx context.Context, a Assignment) error
	LoadCredentials(ctx context.Context) (*GithubCredentials, error)
}

type GithubCredentials struct {
	Token string
}
