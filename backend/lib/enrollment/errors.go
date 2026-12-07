package enrollment

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var NodeEvictedErr = apigen.NewApiErr("This node was evicted from the cluster; reinstall the secondary to enroll a new identity", "node_evicted", http.StatusGone)

func Evicted(err error) bool {
	var ptr *apigen.ApiErr
	if errors.As(err, &ptr) {
		return ptr.Code == http.StatusGone
	}
	var val apigen.ApiErr
	return errors.As(err, &val) && val.Code == http.StatusGone
}
