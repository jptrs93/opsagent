const LOG = "The agent log of this node has the error.";

const UNKNOWN = {
    release: `The install of the release failed. ${LOG}`,
    proxy: `The proxy failed. ${LOG}`,
    profileSsh: `The SSH section of the profile failed. ${LOG}`,
    profileSudo: `The sudo section of the profile failed. ${LOG}`,
    dependencies: `The install of the container runtime failed. ${LOG}`,
};

const TEXT = {
    release: {
        2: "Neither the node's release source nor the published release has this release for the node's architecture.",
        3: "The node could not download the release. It tries again every five minutes.",
        4: "A downloaded binary does not have the hash this release states.",
        5: "A downloaded binary does not run on the node, or reports another version.",
        6: "The node could not write the release to its disk or make it current.",
    },
    proxy: {
        2: "Neither the node's release source nor the published release has the binary of the proxy release for the node's architecture.",
        3: "The node could not download the binary of the proxy release. It tries again every five minutes.",
        4: "The downloaded binary of the proxy release does not have the hash that release states.",
        5: "The node could not write the binary of the proxy release to its disk or make it current.",
        6: "The node could not prepare the image of the proxy.",
        7: "The proxy crashed. Its log is opendeploy-proxy of this node.",
    },
    profileSsh: {
        2: "The machine has no /etc/ssh/sshd_config. Install the OpenSSH server.",
        3: "/etc/ssh/sshd_config has no Include of /etc/ssh/sshd_config.d.",
        4: "The node could not write its files under /etc/ssh.",
        5: "sshd refuses its configuration with the profile in place. The machine keeps the configuration it had.",
        6: "Another sshd configuration sets PasswordAuthentication, AuthorizedKeysFile or AuthorizedKeysCommand before the profile. On an image whose sshd asks a key command first, use the mode Added.",
        7: "sshd could not be reloaded.",
    },
    profileSudo: {
        2: "The machine has no /etc/sudoers. Install sudo.",
        3: "/etc/sudoers has no includedir of /etc/sudoers.d.",
        4: "The node could not write /etc/sudoers.d/zz-opendeploy.",
        5: "visudo refuses the file of the profile.",
    },
    dependencies: {
        2: "The node could not download containerd or runc. It tries again every minute.",
        3: "A downloaded runtime does not have the pinned hash.",
        4: "The node could not write the container runtime to its disk.",
        5: "containerd did not start. See opendeploy-containerd.service on the node.",
    },
};

export const reconcileFailureText = (part, cause) => {
    const n = Number(cause || 0);
    if (!n) return '';
    return TEXT[part][n] || UNKNOWN[part];
};

const ACME_UNKNOWN = "the agent log of the node that ran the order has the error";

const ACME_TEXT = {
    2: "no ingress claims the hostname any more",
    3: "the method or the publishing node changed",
    4: "the attempt ran past its deadline",
    5: "the node that ran the order lost its connection",
    6: "the node restarted during the order",
    7: "the node could not reach the CA",
    8: "the CA's rate limit is reached",
    9: "the CA refused the order",
    10: "the CA offers no challenge of this method",
    11: "the CA could not validate: check that the hostname resolves to the publishing nodes and that port 80 or 443 is reachable",
};

export const acmeFailureReasonText = (reason) => {
    const n = Number(reason || 0);
    if (!n) return '';
    return ACME_TEXT[n] || ACME_UNKNOWN;
};
