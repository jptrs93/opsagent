package laws

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var NodeProfileNotFoundErr = apigen.NewApiErr("Node profile not found", "node_profile_not_found", http.StatusNotFound)
var NodeProfileDuplicateNameErr = apigen.NewApiErr("A node profile with this name already exists", "node_profile_duplicate_name", http.StatusConflict)
var NodeProfileInUseErr = apigen.NewApiErr("A node references this profile", "node_profile_in_use", http.StatusConflict)
