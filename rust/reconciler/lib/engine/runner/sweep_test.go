package runner

import (
	"context"
	"slices"
	"testing"
)

type placements struct {
	ids  []string
	keep bool
}

func (p *placements) ListContainerIDs(context.Context, string) ([]string, error) {
	return slices.Clone(p.ids), nil
}

func (p *placements) Remove(_ context.Context, id string) error {
	if !p.keep {
		i := slices.Index(p.ids, id)
		p.ids = slices.Delete(p.ids, i, i+1)
	}
	return nil
}

func TestDiscardPlacements(t *testing.T) {
	p := &placements{ids: []string{"opendeploy-7-3-42-1", "opendeploy-7-4-42-2", "opendeploy-other"}, keep: true}
	if err := DiscardPlacements(t.Context(), p); err == nil {
		t.Fatal("reconciliation could adopt an old placement after incomplete cleanup")
	}
	p.keep = false
	if err := DiscardPlacements(t.Context(), p); err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(p.ids, []string{"opendeploy-other"}) {
		t.Fatalf("unexpected remaining containers %v", p.ids)
	}
}
