package installer

import (
	"bufio"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"strings"
)

// rootKeyAttempts is how many times a restore asks for the root key at the
// terminal before it gives up.
const rootKeyAttempts = 3

// rootKeySource is where a restore reads the root key of the cluster from: a
// file the operator names, or the terminal. The key is never an argument of
// the command, so it is in no shell history and no process list.
type rootKeySource struct {
	file string
}

func (s rootKeySource) interactive() bool { return s.file == "" }

func (s rootKeySource) describe() string {
	if s.interactive() {
		return "ask for the root key at the terminal"
	}
	return "read the root key from " + s.file
}

func (s rootKeySource) read() (string, error) {
	if s.interactive() {
		return promptRootKey()
	}
	raw, err := os.ReadFile(s.file)
	if err != nil {
		return "", fmt.Errorf("reading the root key: %w", err)
	}
	key := strings.TrimSpace(string(raw))
	if key == "" {
		return "", fmt.Errorf("%s holds no root key", s.file)
	}
	return key, nil
}

// promptRootKey asks for the root key at the controlling terminal, with the
// echo off. It opens /dev/tty and not the standard input, which is the
// script when the installer is run as `curl ... | bash`.
func promptRootKey() (string, error) {
	tty, err := os.OpenFile("/dev/tty", os.O_RDWR, 0)
	if err != nil {
		return "", fmt.Errorf("no terminal to ask for the root key at (%w): pass --root-key-file", err)
	}
	defer tty.Close()
	stty := func(arg string) error {
		cmd := exec.Command("stty", arg)
		cmd.Stdin = tty
		return cmd.Run()
	}
	fmt.Fprint(tty, "Root key of the cluster: ")
	if err := stty("-echo"); err != nil {
		return "", fmt.Errorf("turning the echo of the terminal off: %w", err)
	}
	line, readErr := bufio.NewReader(tty).ReadString('\n')
	echoErr := stty("echo")
	fmt.Fprintln(tty)
	if err := errors.Join(readErr, echoErr); err != nil {
		return "", fmt.Errorf("reading the root key from the terminal: %w", err)
	}
	key := strings.TrimSpace(line)
	if key == "" {
		return "", errors.New("no root key was entered")
	}
	return key, nil
}
