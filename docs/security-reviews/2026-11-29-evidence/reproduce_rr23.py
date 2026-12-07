#!/usr/bin/env python3
"""Checks for RR-23 against the tree this file sits in, via a Go overlay; no source edits.

Node invites, built on 6 December 2026, replace the enrollment listener. A
request for enrolment is a write that the invite of its token authors, so a
caller without a token creates no node. The other reproductions in this
directory were run against v0.0.633 by reproduce.py and are not repeated
here.

Each log line says what a PASS means:
- CLOSED: a request with no token, or with a token no invite holds, is
  refused and writes no block and no node.
- CLOSED: an invite with a limit creates that many nodes and no more, and a
  second request of one key is refused and writes no block.
- CLOSED: a revoked invite creates no node.
- REMAINS: a rejected node keeps its row, and the rejection gives the invite
  nothing back. An invite with no limit creates a node for every key.

Only temporary directories are used. Against v0.0.643 or earlier the tests do
not compile.
Run from a checkout that holds node invites:
  python3 docs/security-reviews/2026-11-29-evidence/reproduce_rr23.py
"""
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]

TEST = r'''
package webuihandler

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func recheckRefusedForAClosedInvite(reply *apigen.WriteReply, err error) bool {
	return err == nil && reply.Result.Refused != nil && reply.Result.Refused.Rejection.Value.Group != nil &&
		reply.Result.Refused.Rejection.Value.Group.Rule == apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED
}

func recheckHasNode(t *testing.T, h *Handler, m enrolMachine) bool {
	t.Helper()
	_, err := h.Store.Queries().GetNodeRowByIdentifier(context.Background(), m.identifier)
	if errors.Is(err, sql.ErrNoRows) {
		return false
	}
	if err != nil {
		t.Fatal(err)
	}
	return true
}

func TestRecheckEnrollmentWithoutANodeInviteCreatesNoNode(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	before := lastBlockSeq(t, h)
	for i, token := range []string{"", "n_1.", "n_999.c2VjcmV0", created.Token + "x", "i_" + created.Token[2:]} {
		machine := newEnrolMachine(t, fmt.Sprintf("192.0.2.%d", 10+i))
		reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), machine.request(token, created.ID))
		if !errors.Is(err, NodeInviteInvalidErr) {
			t.Fatalf("NOT CLOSED: a request with the token %q was answered %+v, %v (RR-23)", token, reply, err)
		}
		if recheckHasNode(t, h, machine) {
			t.Fatalf("NOT CLOSED: a request with the token %q left a node row (RR-23)", token)
		}
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("NOT CLOSED: requests without a valid token wrote blocks %d to %d (RR-23)", before+1, after)
	}
	t.Logf("CLOSED: five requests with no token or with a token no invite holds are refused as node_invite_invalid, and write no block and no node (RR-23)")
}

func TestRecheckANodeInviteBoundsTheNodesItsHolderCreates(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{MaxUses: apigen.Some(uint32(2))})
	first := newEnrolMachine(t, "192.0.2.2")
	second := newEnrolMachine(t, "192.0.2.3")
	third := newEnrolMachine(t, "192.0.2.4")
	first.requested(t, h, created)

	before := lastBlockSeq(t, h)
	for i := 0; i < 20; i++ {
		reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), first.request(created.Token, created.ID))
		if err != nil || reply.Result.Refused == nil {
			t.Fatalf("NOT CLOSED: a repeat of a request was answered %+v, %v (RR-23)", reply, err)
		}
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("NOT CLOSED: 20 repeats of one request wrote blocks %d to %d (RR-23)", before+1, after)
	}

	second.requested(t, h, created)
	before = lastBlockSeq(t, h)
	if reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), third.request(created.Token, created.ID)); !recheckRefusedForAClosedInvite(reply, err) {
		t.Fatalf("NOT CLOSED: a third key with an invite for two nodes was answered %+v, %v (RR-23)", reply, err)
	}
	if recheckHasNode(t, h, third) || lastBlockSeq(t, h) != before {
		t.Fatalf("NOT CLOSED: a request past the limit of its invite left a node or a block (RR-23)")
	}
	t.Logf("CLOSED: an invite with a limit of two creates two nodes; a third key is refused by the rule of a closed invite and 20 repeats of one key are refused, and neither writes a block (RR-23)")
}

func TestRecheckARevokedNodeInviteCreatesNoNode(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	if _, err := h.nodeInvitesRevoke(enforceCtx(1, false), created.ID); err != nil {
		t.Fatal(err)
	}
	machine := newEnrolMachine(t, "192.0.2.2")
	before := lastBlockSeq(t, h)
	if reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), machine.request(created.Token, created.ID)); !recheckRefusedForAClosedInvite(reply, err) {
		t.Fatalf("NOT CLOSED: a request with a revoked invite was answered %+v, %v (RR-23)", reply, err)
	}
	if recheckHasNode(t, h, machine) || lastBlockSeq(t, h) != before {
		t.Fatalf("NOT CLOSED: a request with a revoked invite left a node or a block (RR-23)")
	}
	t.Logf("CLOSED: a request with the token of a revoked invite is refused and writes no block and no node (RR-23)")
}

func TestRecheckWhatANodeInviteLeavesOfRR23(t *testing.T) {
	h := newEnrolTestHandler(t)
	admin := enforceCtx(1, false)
	limited := createNodeInvite(t, h, apigen.NodeInvite{MaxUses: apigen.Some(uint32(1))})
	rejected := newEnrolMachine(t, "192.0.2.2")
	nodeID, blockSeq := rejected.requested(t, h, limited)
	if _, err := h.PostV1NodesEnrollmentsReject(admin, &apigen.EnrollmentRejectRequest{ID: nodeID, ExpectedBlockSeq: blockSeq}); err != nil {
		t.Fatal(err)
	}
	if !recheckHasNode(t, h, rejected) {
		t.Fatalf("CHANGED: a rejected node no longer keeps its row; rewrite what RR-23 leaves")
	}
	next := newEnrolMachine(t, "192.0.2.3")
	if reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), next.request(limited.Token, limited.ID)); !recheckRefusedForAClosedInvite(reply, err) {
		t.Fatalf("CHANGED: a rejection gave the invite a use back: %+v, %v", reply, err)
	}

	open := createNodeInvite(t, h, apigen.NodeInvite{})
	const keys = 25
	for i := 0; i < keys; i++ {
		newEnrolMachine(t, fmt.Sprintf("192.0.2.%d", 20+i)).requested(t, h, open)
	}
	t.Logf("REMAINS: a rejected node keeps its row for good and stays counted against its invite, and an invite with no limit created a node for each of %d keys. The holder of a link is bounded by the limit a user gave the invite, by the limiter of the route and by a revoke (RR-23)", keys)
}
'''


def main():
    head = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=ROOT, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    with tempfile.TemporaryDirectory(prefix="opendeploy-recheck-overlay-") as temp:
        temp = pathlib.Path(temp)
        testfile = temp / "security_recheck_20261206_rr23_test.go"
        testfile.write_text(TEST)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": {str(ROOT / "backend/app/primary/webuihandler/security_recheck_20261206_rr23_test.go"): str(testfile)}}))
        result = subprocess.run(
            ["go", "test", "-overlay", str(overlay), "-count=1", "-run", "^TestRecheck(EnrollmentWithoutANodeInviteCreatesNoNode|ANodeInviteBoundsTheNodesItsHolderCreates|ARevokedNodeInviteCreatesNoNode|WhatANodeInviteLeavesOfRR23)$", "-v", "./app/primary/webuihandler"],
            cwd=ROOT / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = f"# RR-23 checks against {head} (PASS = closed, or what remains is as stated)\n{result.stdout}"
    (HERE / "rr23-checks.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
