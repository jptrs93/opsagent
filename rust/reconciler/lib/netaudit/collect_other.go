//go:build !linux

package netaudit

import (
	"context"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
)

const supported = false

func auditOnce(context.Context, *network.Manager) {}
