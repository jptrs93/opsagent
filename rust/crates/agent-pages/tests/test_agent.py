"""Offline tests of the served module with the generated client schema."""
import base64
import pathlib
import sys
import tempfile
import unittest
from unittest.mock import patch

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "pages"))
import opendeploy as od


def invitation(cluster, seed):
    material = cluster + (3).to_bytes(8, "big") + (5).to_bytes(8, "big") + seed
    return "ai_" + base64.urlsafe_b64encode(material).decode().rstrip("=")


class AgentTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.client = od.Client("https://example.org", directory.name)

    def test_signing_vector(self):
        """Verify the agent signature against Appendix D, including both partitions."""
        key = Ed25519PrivateKey.generate()
        update = self.client.mutation("Update", "PlainValue", dict(
            id=18, space_id=2, value="info"), 18, 4)
        with patch("os.urandom", return_value=bytes(range(1, 9))):
            write = self.client._proposal("EntityWrites", 7, -1, [update],
                                          bytes([17]) * 32, 5, key)
        proof = write["signature"]
        self.assertEqual(proof[:-64], bytes.fromhex("080512440a420a40"))
        key.public_key().verify(proof[-64:], bytes.fromhex(
            "6acf70e345ffc79e9afb10538f8743385bd5906c181fa6456d973bbfe8837db1"))

    def test_placements_have_their_own_versions_and_typed_keys(self):
        state = od.State(self.client.schema)
        for kind, field in [("PlainValuePlacement", "plain_value_id"),
                            ("AssetPlacement", "asset_id"), ("SecretPlacement", "secret_id")]:
            placement = {field: 9, "space_id": 2, "key": "x", "directory_id": None}
            state.core[(2, 2, 3, 9, 3)] = {kind + "Wrapper": {
                "metadata": {"authorship": {"version": 3}}, "value": placement}}
            entity = state.get(kind, 9)
            self.assertEqual(entity.version, 3)
            self.assertEqual(entity.value, placement)

    def test_invitation_packet_in_encoding_guide(self):
        guide = pathlib.Path(od.__file__).with_name("guide") / "encoding.txt"
        packet = bytes.fromhex(guide.read_text().split("nonce 01 through 08.")[1].split("its Result:")[0])
        seed = bytes(range(32))
        cluster = bytes([8]) * 32
        link = invitation(cluster, seed)
        key = Ed25519PrivateKey.from_private_bytes(bytes([3]) * 32)
        def exchange(op, value):
            request = self.client.codec.payload("protocols.AgentAccessRequest", value)
            frame = od.V(1) + od.V(self.client.schema["operations"][op]["id"]) + od.L(b"\x0a" + od.L(request))
            self.assertEqual(len(frame).to_bytes(4, "big") + frame, packet)
            return dict(pickup_secret=b"pickup", credential=dict(secret=b"bearer"), approval_code="code")
        self.client.call = exchange
        with patch.object(Ed25519PrivateKey, "generate", return_value=key), patch("time.time", return_value=1700000000), patch("os.urandom", return_value=bytes(range(1, 9))):
            self.client.request(link)

    def test_request_needs_a_registered_copy(self):
        legacy = "ai_3." + base64.urlsafe_b64encode(bytes(64)).decode().rstrip("=")
        for link in [legacy, "ai_" + "A" * 107, invitation(bytes(32), bytes(32)) + "="]:
            with self.assertRaises(ValueError):
                self.client.request(link)

    def test_collect(self):
        for mode in ("TrustedLeader", "VerifiedWrites"):
            with self.subTest(mode=mode):
                self.flow(mode)

    def test_user_profile_update_is_a_complete_entity(self):
        c = self.client
        self.assertNotIn("RenameAccount", c.schema["operations"])
        self.assertNotIn("ViewedUpdates", c.schema["operations"])
        profile = dict(user_id=7, name="new name", email="test@example.org")
        update = c.mutation("Update", "UserProfile", profile, 7, 3)
        self.assertEqual(c.codec.decode("core.UserProfile", update["body"]["payload"]), profile)
        user = dict(id=7, web_authn_id=bytes(range(32)), status="Active", invite=4)
        approval = c.mutation("Update", "User", user, 7, 2)
        self.assertEqual(c.codec.decode("core.User", approval["body"]["payload"]), user)
        self.assertNotIn("UserPassword", c.schema["entities"])
        self.assertNotIn("ChangePassword", c.schema["operations"])

    def flow(self, mode):
        c = self.client
        cluster = bytes([8]) * 32
        seed = bytes(range(32))
        issuer = Ed25519PrivateKey.from_private_bytes(seed)
        link = invitation(cluster, seed)
        active = False
        public = None

        def exchange(op, value):
            nonlocal active, public
            if op == "RequestAgentSession":
                intent = value["intent"]
                self.assertEqual(intent["invite"], 3)
                self.assertEqual(intent["key_id"], 5)
                self.assertNotIn("link", value)
                issuer.public_key().verify(value["signature"], b"OpenDeploy/agent-request/v1" + cluster
                                           + c.codec.payload("protocols.AgentAccessIntent", intent))
                public = intent["signing_key"]
                return dict(pickup_secret=b"pickup", credential=dict(secret=b"bearer"), approval_code="code")
            if op == "CollectAgentSession":
                self.assertEqual(value["pickup_secret"], b"pickup")
                if active:
                    raise od.Refused(op, dict(reason="Denied"))
                if not value["activation"]:
                    key = dict(id=9, user_id=1, public_key=public, status="AwaitingCollection",
                               lifetime=3600000, user_key_id=2)
                    return dict(status="Approved", cluster=cluster, issued_at=100, pending_key=key)
                write = value["activation"]
                self.assertEqual(write["header"]["author_kind"], "Agent")
                self.assertIsNone(write["header"]["session"])
                self.assertIsNotNone(write["signature"])
                change, = write["mutations"]
                self.assertEqual(change["header"]["version"], 2)
                key = c.codec.decode("core.AgentSigningKey", change["body"]["payload"])
                self.assertEqual((key["status"], key["public_key"]), ("Active", public))
                active = True
                if mode == "VerifiedWrites":
                    raise ConnectionError("lost collection reply")
                return dict(status="Active")
            self.assertEqual(op, "ResumeSession")
            self.assertTrue(active)
            self.assertEqual(value["secret"], b"bearer")
            return dict(kind="Agent", principal_id=1, cluster=cluster, write_trust=mode)

        c.call = exchange
        self.assertEqual(c.request(link), "code")
        if mode == "VerifiedWrites":
            with self.assertRaises(ConnectionError):
                c.collect()
        c.collect()
        self.assertEqual(c.kept("token"), b"bearer")
        self.assertEqual(Ed25519PrivateKey.from_private_bytes(c.kept("key")).public_key().public_bytes_raw(), public)

        def rotate(op, value):
            if op == "CustodialKey":
                return dict(cluster=cluster, key=dict(scope=value["scope"], epoch=4,
                            state={"Established": {"public_key": bytes(32)}}))
            self.assertEqual(op, "RotateCustodialKeys")
            self.assertEqual(value["header"]["operation_id"], c.schema["operations"][op]["id"])
            self.assertTrue(value["signature"])
            change, = value["mutations"]
            self.assertEqual(change["header"]["kind"], "Create")
            return c.codec.decode("core.CustodialKey", change["body"]["payload"])

        c.call = rotate
        for scope, kind in (("ingress", {"IngressScope": {}}), ("leader", {"LeaderScope": {}}), (7, {"SpaceScope": {"id": 7}})):
            self.assertEqual(c.rotate_custodial_keys(scope),
                             dict(id=0, scope={"kind": kind}, epoch=5, state={"Pending": {}}))
        c.call = lambda op, value: dict(cluster=cluster, key=dict(scope={"kind": {"SpaceScope": {"id": 7}}}))
        with self.assertRaises(ValueError):
            c.rotate_custodial_keys("ingress")

        session = dict(id=12, user_id=1, session_id="handle", status="Active",
                       requesting_address="local", approval_code="test", invite=3,
                       token=dict(hash=b"h" * 32, prefix="a_handle", lifetime=3600000),
                       requested_signing_key=public, signing_key_id=9)
        c.session["session_id"] = 12
        state = od.State(c.schema)
        state.core[(4, 1, 2, 12)] = {"AgentSessionWrapper": {
            "value": session, "metadata": {"authorship": {"version": 3}}}}
        c.state = lambda: state
        writes = []
        c.call = lambda operation, write: writes.append((operation, write))
        c.revoke_signing_key()
        (c.dir / "key").unlink()
        c.revoke_session()
        (key_op, key_write), (session_op, session_write) = writes
        self.assertEqual((key_op, session_op), ("RevokeAgentSigningKey", "RevokeAgentSession"))
        self.assertIsNotNone(key_write["signature"])
        self.assertIsNone(session_write["signature"])
        self.assertIsNone(c.session)
        for op, write in writes:
            self.assertEqual(write["header"]["operation_id"], c.schema["operations"][op]["id"])
            self.assertEqual(len(write["header"]["nonce"]), 8)
            self.assertIsNone(write["header"]["session"])
        change, = session_write["mutations"]
        self.assertEqual(change["header"]["version"], 4)
        self.assertEqual(c.codec.decode("reported.AgentSession", change["body"]["payload"]),
                         dict(session, status="Revoked"))
