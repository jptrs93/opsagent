package laws

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var ServiceAccountNotFoundErr = apigen.NewApiErr("Service account not found", "service_account_not_found", http.StatusNotFound)
var ServiceAccountDuplicateNameErr = apigen.NewApiErr("A service account with this name already exists", "service_account_duplicate_name", http.StatusConflict)
var ServiceAccountInUseErr = apigen.NewApiErr("A deployment runs as this service account, or a grant selects it", "service_account_in_use", http.StatusConflict)
