package ainit

import (
	"fmt"
	"os"

	"github.com/jptrs93/goutil/envu"
)

type Command string

const (
	CommandHost           Command = "host"
	CommandContainers     Command = "containers"
	CommandProvision      Command = "provision"
	CommandVersion        Command = "--version"
	CommandRawLogConsumer Command = "raw-binary-log-consumer"
	CommandNetproxy       Command = "dataplane"
	commandTest           Command = "test"
)

var Args struct {
	Program string
	Command Command
}

func initArgs() {
	Args.Program = os.Args[0]
	if envu.IsTestBasedOnArgs() {
		Args.Command = commandTest
		return
	}
	if len(os.Args) > 1 {
		Args.Command = Command(os.Args[1])
		switch Args.Command {
		case CommandHost, CommandContainers, CommandProvision, CommandVersion, CommandRawLogConsumer, CommandNetproxy:
			return
		}
	}
	fmt.Fprintln(os.Stderr, "usage: opendeploy-reconciler host|containers|provision|dataplane|raw-binary-log-consumer|--version")
	os.Exit(2)
}
