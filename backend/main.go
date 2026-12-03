package main

import (
	"context"
	"embed"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"os/signal"
	"syscall"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/installer"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/app/primary"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/secondary"
	"github.com/jptrs93/opsagent/backend/lib/log/logconsumer"
)

//go:generate sh -c "cd ../frontend && pnpm install && pnpm run build"
//go:embed web/dist
var fsys embed.FS

func main() {
	switch ainit.Args.Command {
	case ainit.CommandInstall, ainit.CommandUpgrade, ainit.CommandUninstall:
		if err := installer.Run(os.Args); err != nil {
			_, _ = fmt.Fprintf(os.Stderr, "\nerror: %v\n", err)
			os.Exit(1)
		}
	case ainit.CommandRawLogConsumer:
		if err := logconsumer.RunRawBinaryProcess(os.Args); err != nil {
			_, _ = fmt.Fprintf(os.Stderr, "\nerror: %v\n", err)
			os.Exit(1)
		}
	case ainit.CommandNetproxy:
		ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer stop()
		err := netproxy.Run(ctx)
		if err != nil {
			slog.ErrorContext(ctx, "opendeploy net stopped with error", "err", err)
			stop() // Clean up before os.Exit, which skips deferred calls.
			os.Exit(1)
		}
		slog.InfoContext(ctx, "opendeploy net stopped")
	case ainit.CommandLitestream:
		ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer stop()
		if err := backup.RunChildProcess(ctx); err != nil {
			_, _ = fmt.Fprintf(os.Stderr, "\nerror: %v\n", err)
			stop() // Clean up before os.Exit, which skips deferred calls.
			os.Exit(1)
		}
	case ainit.CommandPrimary:
		ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer stop()
		if run, ok := map[string]func(context.Context) error{
			ainit.SubcommandRebuildTables: primary.RebuildTables,
			ainit.SubcommandNewRootKey:    primary.NewRootKey,
		}[ainit.Args.Subcommand]; ok {
			if err := run(ctx); err != nil {
				_, _ = fmt.Fprintf(os.Stderr, "\nerror: %v\n", err)
				stop()
				os.Exit(1)
			}
			return
		}
		err := primary.Run(ctx, fsys)
		if err != nil {
			if errors.Is(err, primary.ErrRestartRequired) {
				slog.InfoContext(ctx, "opendeploy primary stopped for restart", "err", err)
			} else {
				slog.ErrorContext(ctx, "opendeploy primary stopped with error", "err", err)
			}
			stop() // Clean up before os.Exit, which skips deferred calls.
			os.Exit(1)
		}
	case ainit.CommandSecondary:
		ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer stop()
		secondary.Run(ctx)
	default:
		panic(fmt.Sprintf("unsupported command after argument parsing: %s", ainit.Args.Command))
	}
}
