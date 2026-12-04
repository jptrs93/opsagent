package webuihandler

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var InvalidSpaceErr = apigen.NewApiErr("Invalid space", "invalid_space", http.StatusBadRequest)
var SpaceNotFoundErr = apigen.NewApiErr("Space not found", "space_not_found", http.StatusNotFound)
