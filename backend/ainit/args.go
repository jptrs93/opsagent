package ainit

import (
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"

	"github.com/jptrs93/goutil/envu"
)

type Command string

const (
	CommandPrimary        Command = "primary"
	CommandSecondary      Command = "secondary"
	CommandInstall        Command = "install"
	CommandProvision      Command = "provision"
	CommandVersion        Command = "--version"
	CommandUpgrade        Command = "upgrade"
	CommandUninstall      Command = "uninstall"
	CommandRawLogConsumer Command = "raw-binary-log-consumer"
	CommandNetproxy       Command = "dataplane"
	commandTest           Command = "test"
)

type Arguments struct {
	Program    string
	Command    Command
	Subcommand string
	Installer  bool
}

const (
	SubcommandRebuildTables     = "rebuild-tables"
	SubcommandNewRootKey        = "new-root-key"
	SubcommandFoundingMaterial  = "founding-material"
	SubcommandRehearseMigration = "rehearse-migration"
	SubcommandMigrationStatus   = "migration-status"
)

var Args Arguments

func initArgs() {
	Args = Arguments{Program: programName()}
	if envu.IsTestBasedOnArgs() {
		Args.Command = commandTest
		return
	}
	if len(os.Args) < 2 {
		usage(os.Stderr, Args.Program)
		os.Exit(2)
	}

	// Provisioning the container service and reporting the paired release
	// are commands of the standalone reconciler only.
	cmd := Command(os.Args[1])
	if cmd == CommandProvision || cmd == CommandVersion {
		name := filepath.Base(Args.Program)
		if name == "reconciler" || strings.HasPrefix(name, "opendeploy-reconciler") {
			Args.Command = cmd
			Args.Installer = cmd == CommandProvision
			return
		}
	}
	switch cmd {
	case CommandPrimary:
		Args.Command = CommandPrimary
		if len(os.Args) > 2 {
			if os.Args[2] != SubcommandRebuildTables && os.Args[2] != SubcommandNewRootKey && os.Args[2] != SubcommandFoundingMaterial && os.Args[2] != SubcommandRehearseMigration && os.Args[2] != SubcommandMigrationStatus {
				usage(os.Stderr, Args.Program)
				fmt.Fprintf(os.Stderr, "\nunknown primary subcommand: %s\n", os.Args[2])
				os.Exit(2)
			}
			Args.Subcommand = os.Args[2]
		}
	case CommandSecondary:
		Args.Command = CommandSecondary
	case CommandInstall:
		Args.Command = CommandInstall
		Args.Installer = true
	case CommandUpgrade:
		Args.Command = CommandUpgrade
		Args.Installer = true
	case CommandUninstall:
		Args.Command = CommandUninstall
		Args.Installer = true
	case CommandRawLogConsumer:
		Args.Command = CommandRawLogConsumer
	case CommandNetproxy:
		Args.Command = CommandNetproxy
	default:
		usage(os.Stderr, Args.Program)
		fmt.Fprintf(os.Stderr, "\nunknown command: %s\n", os.Args[1])
		os.Exit(2)
	}
}

func programName() string {
	if len(os.Args) == 0 || os.Args[0] == "" {
		return "opendeploy"
	}
	return os.Args[0]
}

func usage(w io.Writer, prog string) {
	fmt.Fprintf(w, `%[1]s - deployment management server
Usage:
  %[1]s primary
  %[1]s primary rebuild-tables
  %[1]s primary new-root-key
  %[1]s primary founding-material
  %[1]s primary rehearse-migration
  %[1]s primary migration-status
  %[1]s secondary
  %[1]s install primary [--version vX.Y.Z|latest] [--http-only true] [--web-listen :8080] [--web-hosts host1,host2] [--web-tls-self-signed true] [--web-tls-cert-pem-file cert.pem] [--require-passkey true] [--cluster-listen :9443] [--dry-run]
  %[1]s install secondary --cluster-addr host:9443 --invite <node invite link> [--version vX.Y.Z|latest] [--dry-run]
  %[1]s upgrade [--version vX.Y.Z|latest] [--dry-run]
  %[1]s uninstall [--purge] [--yes] [--dry-run]
  %[1]s dataplane

Commands:
  primary     Run the primary HTTP server and cluster listeners.
              With rebuild-tables: rebuild the materialised tables from the write log and exit (run while the primary is stopped).
              With new-root-key: replace the root key of the cluster, print the new one and exit (run while the primary is stopped).
              With founding-material: print the public founding material prepared for the migration and exit (run while the primary is stopped).
              With rehearse-migration: migrate a snapshot of the write log into a temporary directory, check it, print a report and exit (the primary may run; nothing of the cluster changes).
              With migration-status: print how far the storage of the next format reaches beside the write log and exit (the primary may run).
  secondary   Run a secondary that enrolls with and connects to the primary.
  install     Fresh install of a primary or secondary.
  upgrade     In-place upgrade of the installed node.
  uninstall   Stop services and containers, remove network state, units, and binary; --purge also wipes all data.
  dataplane    Internal netproxy process.
`, prog)
}
