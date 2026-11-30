package secondary

import (
	"context"
	"fmt"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type PrimaryPlainValueProvider struct {
	capi *apigen.OpsagentClusterV1Capi
}

func NewPrimaryPlainValueProvider(baseURL string, client *http.Client) *PrimaryPlainValueProvider {
	return &PrimaryPlainValueProvider{
		capi: apigen.NewOpsagentClusterV1Capi(baseURL, apigen.WithOpsagentClusterV1CapiHTTPClient(client)),
	}
}

func (p *PrimaryPlainValueProvider) FetchPlainValues(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	resp, err := p.capi.GetV1ClusterPlainValues(ctx, &apigen.ClusterPlainValuesRequest{Refs: apigen.PlainValueRefs(refs)})
	if err != nil {
		return nil, fmt.Errorf("fetching plain values from primary: %w", err)
	}
	values := make(map[apigen.ValueRef]string, len(resp.Items))
	for _, item := range resp.Items {
		values[item.Ref.Ref()] = item.Value
	}
	return values, nil
}
