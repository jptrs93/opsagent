// migrate-primary converts a format-8 primary backup to a new SQLite file.
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"os"

	"github.com/jptrs93/opsagent/backend/storage/primarydb2/migrate"
)

func main() {
	if len(os.Args) < 5 || os.Args[1] != "upgrade" {
		fmt.Fprintln(os.Stderr, "usage: migrate-primary upgrade PUBLIC.json SOURCE.db NEW.db [WORKER.db ...]")
		os.Exit(2)
	}
	var founding migrate.Founding
	data, err := os.ReadFile(os.Args[2])
	if err == nil {
		err = json.Unmarshal(data, &founding)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	report, err := migrate.Run(context.Background(), os.Args[3], os.Args[4], founding, os.Args[5:]...)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Printf("%+v\n", report)
}
