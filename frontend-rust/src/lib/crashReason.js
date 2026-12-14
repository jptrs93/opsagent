const STOPPED = "The agent stopped this container: ";

const CRASH_REASON_TEXT = {
    1: `${STOPPED}its network could not be recovered after an agent restart.`,
    2: `${STOPPED}its address could not be published.`,
    3: `${STOPPED}its readiness listener failed.`,
    4: "The agent gave up on this container: it did not report ready before the readiness timeout.",
    5: "The agent could not start this container: check the image and the user it runs as. The agent's log on the node has the error.",
    6: "Out of memory: this container passed its memory limit and was killed. Raise the memory the deployment states, or lower what the workload uses.",
    7: "Out of memory: the node ran short of memory and the kernel killed this container. It did not pass a limit of its own.",
    8: "Device unavailable: the node could not give this container a GPU. Check the NVIDIA Container Toolkit on the node and that the GPU is still there.",
};

const CRASH_REASON_LABEL = {
    1: "network recovery failed",
    2: "network publish failed",
    3: "readiness listener failed",
    4: "readiness timed out",
    5: "start failed",
    6: "out of memory: passed its memory limit",
    7: "out of memory: the node ran short",
    8: "device unavailable",
};

export const crashReasonLabel = (reason) => {
    const n = Number(reason || 0);
    if (!n) return '';
    return CRASH_REASON_LABEL[n] || `reason ${n}`;
};

export const crashReasonText = (reason) => {
    const n = Number(reason || 0);
    if (!n) return '';
    return CRASH_REASON_TEXT[n] || "The agent stopped this container. This version of the Web UI does not know why.";
};
