#!/usr/bin/env node
import {spawn} from "node:child_process";
import {mkdir} from "node:fs/promises";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import {fileURLToPath, pathToFileURL} from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const frontend = path.resolve(here, "../..");
const playwrightPath = path.resolve(frontend, "../testing-vms/e2e/node_modules/playwright/index.mjs");
const {chromium} = await import(pathToFileURL(playwrightPath).href);

const THEMES = ["slate", "graphite", "classic"];

const args = (() => {
    const out = {theme: "all", shots: "", out: path.join(os.tmpdir(), "shots"), port: 5199, width: 1440, height: 900, scale: 1};
    const argv = process.argv.slice(2);
    for (let i = 0; i < argv.length; i++) {
        const [flag, inline] = argv[i].split("=");
        const key = flag.replace(/^--/, "");
        if (!(key in out)) throw new Error(`unknown flag ${flag}`);
        const value = inline ?? argv[++i];
        out[key] = typeof out[key] === "number" ? Number(value) : value;
    }
    return out;
})();

const nav = (page, key) => page.getByTestId(`nav-${key}`).click();
const tab = (page, id) => page.getByTestId(id).click();
const noLoading = async (page) => {
    await page.waitForFunction(() => !/Loading…|Loading\.\.\./.test(document.body.innerText), null, {timeout: 8000}).catch(() => {});
};
const rowByText = async (page, text, scope = "table") => {
    const row = page.locator(`${scope} tr`, {hasText: text}).first();
    await row.waitFor({timeout: 5000});
    await row.click();
};
const statusRow = (page, name) => page.getByTestId(`deployment-row-${name}`).first();
const openDeletedList = async (page) => {
    await page.getByTestId("deleted-deployments-button").click();
    await page.locator("[data-testid^='deleted-deployments-row-'][data-deployment-name='legacy-admin']").waitFor();
};
const openDeleted = async (page, name) => {
    await openDeletedList(page);
    await page.locator(`[data-testid^='deleted-deployments-row-'][data-deployment-name='${name}']`)
        .locator("[data-testid^='deleted-deployments-open-']").click();
    await page.getByTestId("deleted-deployment-inspector").waitFor();
};
const pickLogsDeployment = async (page, name, space) => {
    await page.getByTestId("logs-deployment-select").click();
    await page.getByTestId("logs-deployment-select-menu").getByRole("menuitemradio")
        .filter({has: page.getByText(name, {exact: true})}).filter({hasText: space}).first().click();
};

const moveState = (page, state) => page.locator(`[data-testid='space-move-overlay'][data-state='${state}']`).waitFor();
const openDeploymentMove = async (page, name, spaceId) => {
    await page.getByTestId("state-filter").click();
    const stoppedRow = page.getByTestId("state-filter-row-stopped");
    if (await stoppedRow.getAttribute("aria-checked") !== "true") await stoppedRow.click();
    await page.mouse.click(2, 2);
    await statusRow(page, name).locator("td").first().click();
    await page.getByTestId("deployment-inspector").getByTestId("deployment-move").click();
    await page.getByTestId("space-move-destination").selectOption(String(spaceId));
};
const openValueMove = async (page, name, spaceId) => {
    await nav(page, "secrets");
    await rowByText(page, name);
    await page.getByRole("button", {name: "Move", exact: true}).click();
    const dialog = page.getByRole("dialog").filter({hasText: `Move ${name}`});
    await dialog.getByLabel("Destination space", {exact: true}).selectOption(String(spaceId));
    await dialog.getByRole("button", {name: "/", exact: true}).click();
};

// Each shot: view (app|login|rootKey|invite|recover), steps(page), optional clip.
const SHOTS = {
    "status": {steps: async (p) => { await statusRow(p, "billing-cron").waitFor(); }},
    "status-inspector": {steps: async (p) => {
        await statusRow(p, "api").locator("td").first().click();
        await p.getByTestId("deployment-inspector").waitFor();
    }},
    "status-history": {steps: async (p) => {
        await statusRow(p, "api").locator("td").first().click();
        await p.getByTestId("deployment-inspector").getByRole("button", {name: "History"}).click();
        await p.waitForTimeout(400);
    }},
    "status-editor": {steps: async (p) => {
        await statusRow(p, "web").hover();
        await statusRow(p, "web").getByRole("button", {name: "Update"}).click();
        await p.locator("[data-testid^='deployments-tab-']").nth(1).waitFor();
        await p.waitForTimeout(1200);
    }},
    "status-pending": {steps: async (p) => {
        await p.getByTestId("deployments-space-filter").waitFor();
        await statusRow(p, "trainer").locator("td").first().click();
        await p.getByTestId("deployment-inspector").waitFor();
    }},
    "status-devices": {steps: async (p) => {
        await statusRow(p, "worker").locator("td").first().click();
        await p.getByTestId("deployment-inspector").waitFor();
    }},
    "status-editor-resources": {steps: async (p) => {
        await statusRow(p, "worker").hover();
        await statusRow(p, "worker").getByRole("button", {name: "Update"}).click();
        await p.locator("[data-testid^='deployments-tab-']").nth(1).waitFor();
        await p.getByTestId("deployment-editor-mode-ui").click();
        await p.getByTestId("deployment-resources-configure").click();
        await p.getByTestId("deployment-memory-value").waitFor();
    }},
    "status-create": {steps: async (p) => {
        await p.getByTestId("add-deployment-button").click();
        await p.locator("[data-testid^='deployments-tab-']").nth(1).waitFor();
        await p.waitForTimeout(1200);
    }},
    "dialog-deleted-deployments": {steps: async (p) => {
        await openDeletedList(p);
    }},
    "dialog-deleted-deployments-space": {steps: async (p) => {
        await openDeletedList(p);
        await p.getByTestId("deleted-deployments-space").click();
        await p.getByTestId("deleted-deployments-space-row-4").click();
        await p.locator("[data-testid^='deleted-deployments-row-'][data-deployment-name='mailhog']").waitFor();
        await p.getByTestId("deleted-deployments-older").click();
        await p.getByTestId("deleted-deployments-count").filter({hasText: "26–31 of 31"}).waitFor();
    }},
    "status-deleted": {steps: async (p) => {
        await openDeleted(p, "checkout-v1");
        await p.getByTestId("deleted-deployment-inspector").getByText("Last instances").waitFor();
    }},
    "status-deleted-history": {steps: async (p) => {
        await openDeleted(p, "checkout-v1");
        await p.getByTestId("deleted-deployment-inspector").getByRole("button", {name: "History"}).click();
        await p.waitForTimeout(500);
    }},
    "dialog-deleted-run-report": {steps: async (p) => {
        await openDeleted(p, "checkout-v1");
        await p.locator("[data-testid^='instance-rst-open-checkout-v1-']").first().click();
        await p.getByText("connected to database").first().waitFor();
    }},
    "logs-deleted": {steps: async (p) => {
        await openDeleted(p, "checkout-v1");
        await p.getByTestId("deleted-deployment-logs").click();
        await p.getByTestId("logs-deleted-note").waitFor();
        await p.waitForFunction(() => window.__logsResult?.records?.length > 0, null, {timeout: 8000});
        await p.waitForTimeout(400);
    }},
    "metrics-deleted": {steps: async (p) => {
        await openDeleted(p, "checkout-v1");
        await p.getByTestId("deleted-deployment-metrics").click();
        await p.getByTestId("metrics-deleted-note").waitFor();
        await p.getByTestId("metrics-chart-cpu-svg").waitFor();
        await p.waitForTimeout(400);
    }},
    "dialog-run-report": {steps: async (p) => {
        await p.getByTestId("deployment-restarts-open-billing-cron").click();
        await p.getByText("panic: billing").first().waitFor();
    }},
    "status-crash-reason": {steps: async (p) => {
        await p.getByTestId("deployment-row-api").nth(1).locator("td").first().click();
        await p.locator("[data-testid^='deployment-crash-reason-api-']").waitFor();
    }},
    "dialog-run-report-reason": {steps: async (p) => {
        await p.getByTestId("deployment-row-api").nth(1).locator("td").first().click();
        await p.locator("[data-testid^='deployment-crash-reason-api-']").waitFor();
        await p.locator("[data-testid^='instance-rst-open-api-']").first().click();
        await p.getByTestId("run-report-crash-reason").waitFor();
    }},
    "dialog-move-deployment": {steps: async (p) => {
        await openDeploymentMove(p, "reports", 1);
        await moveState(p, "ready");
    }},
    "dialog-move-deployment-refused": {steps: async (p) => {
        await openDeploymentMove(p, "postgres", 3);
        await moveState(p, "refused");
    }},
    "dialog-move-value": {steps: async (p) => {
        await openValueMove(p, "log_level", 1);
        await moveState(p, "ready");
    }},
    "dialog-move-value-refused": {steps: async (p) => {
        await openValueMove(p, "postgres_password", 1);
        await moveState(p, "refused");
    }},
    "secrets": {steps: async (p) => { await nav(p, "secrets"); await p.getByText("session_signing_key").first().waitFor(); }},
    "secrets-inspector": {steps: async (p) => {
        await nav(p, "secrets");
        await rowByText(p, "postgres_password");
        await p.waitForTimeout(300);
    }},
    "dialog-secret-value": {steps: async (p) => {
        await nav(p, "secrets");
        await p.getByRole("button", {name: "Edit grafana_admin_password"}).click();
        await p.waitForTimeout(800);
    }},
    "assets": {steps: async (p) => { await nav(p, "assets"); await p.getByText("favicon.ico").first().waitFor(); }},
    "assets-inspector": {steps: async (p) => {
        await nav(p, "assets");
        await rowByText(p, "nginx.conf");
        await p.waitForTimeout(600);
    }},
    "logs": {steps: async (p) => {
        await nav(p, "logs");
        await pickLogsDeployment(p, "api", "prod");
        await p.waitForFunction(() => window.__logsResult?.records?.length > 0, null, {timeout: 8000});
        await p.waitForTimeout(400);
    }},
    "deployment-select": {steps: async (p) => {
        await nav(p, "logs");
        await pickLogsDeployment(p, "api", "prod");
        await p.waitForFunction(() => window.__logsResult?.records?.length > 0, null, {timeout: 8000});
        await p.getByTestId("logs-deployment-select").click();
        await p.getByTestId("logs-deployment-select-menu").waitFor();
        await p.getByTestId("logs-deployment-select-menu").getByRole("menuitemradio").nth(3).hover();
    }},
    "deployment-select-search": {steps: async (p) => {
        await nav(p, "logs");
        await p.getByTestId("logs-deployment-select").click();
        await p.getByTestId("logs-deployment-select-search").fill("web st");
    }},
    "metrics": {steps: async (p) => { await nav(p, "metrics"); await p.getByTestId("metrics-overview-table").waitFor(); }},
    "metrics-info-tip": {steps: async (p) => {
        await nav(p, "metrics");
        await p.getByTestId("metrics-overview-table").waitFor();
        await p.getByTestId("metrics-overview-sort-mem-info").click();
        await p.getByTestId("info-tip-card").waitFor();
    }},
    "metrics-deployment": {steps: async (p) => {
        await nav(p, "metrics");
        await p.getByTestId("metrics-overview-table").waitFor();
        await p.getByTestId("metrics-overview-row-api").first().click();
        await p.waitForFunction(() => window.__metricsResult?.runs?.length > 0, null, {timeout: 20000});
        await p.getByTestId("metrics-chart-cpu").waitFor();
        await p.waitForTimeout(400);
    }},
    "metrics-chart-expanded": {steps: async (p) => {
        await nav(p, "metrics");
        await p.getByTestId("metrics-overview-table").waitFor();
        await p.getByTestId("metrics-overview-row-api").first().click();
        await p.getByTestId("metrics-chart-cpu-svg").waitFor();
        await p.getByTestId("metrics-chart-cpu-expand").click();
        await p.waitForTimeout(300);
    }},
    "metrics-three-columns": {steps: async (p) => {
        await nav(p, "metrics");
        await p.getByTestId("metrics-overview-table").waitFor();
        await p.getByTestId("metrics-overview-row-api").first().click();
        await p.getByTestId("metrics-chart-cpu-svg").waitFor();
        await p.getByTestId("metrics-columns-3").click();
        await p.waitForTimeout(300);
    }},
    "metrics-nodes": {steps: async (p) => {
        await nav(p, "metrics");
        await tab(p, "metrics-tab-nodes");
        await p.getByTestId("metrics-nodes-table").waitFor();
    }},
    "metrics-node": {steps: async (p) => {
        await nav(p, "metrics");
        await tab(p, "metrics-tab-nodes");
        await p.getByTestId("metrics-nodes-row-worker-a").click();
        await p.waitForFunction(() => window.__metricsNodeResult?.fields > 0, null, {timeout: 20000});
        await p.getByTestId("metrics-node-chart-cpu").waitFor();
        await p.waitForTimeout(400);
    }},
    "users": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("user-row-1").waitFor(); }},
    "users-grants": {steps: async (p) => { await nav(p, "users"); await tab(p, "users-tab-grants"); await p.locator('[data-testid^="grant-row-"]').first().waitFor(); }},
    "users-accounts": {steps: async (p) => { await nav(p, "users"); await tab(p, "users-tab-accounts"); await p.getByTestId("service-account-row-billing").waitFor(); }},
    "users-account-grant": {steps: async (p) => {
        await nav(p, "users"); await tab(p, "users-tab-accounts");
        await p.getByTestId("service-account-grant-ci").click();
        await p.getByTestId("grant-account-2").waitFor();
    }},
    "deployment-runs-as": {steps: async (p) => {
        await statusRow(p, "billing-cron").hover();
        await statusRow(p, "billing-cron").getByRole("button", {name: "Update"}).click();
        await p.getByTestId("deployment-editor-mode-ui").click();
        await p.getByTestId("deployment-service-account-select").waitFor();
        await p.waitForTimeout(1200);
    }},
    "users-templates": {steps: async (p) => { await nav(p, "users"); await tab(p, "users-tab-templates"); await p.getByTestId("template-row-1").waitFor(); }},
    "users-invites": {steps: async (p) => { await nav(p, "users"); await tab(p, "users-tab-invites"); await p.getByTestId("invite-row-1").waitFor(); }},
    "users-invite-dialog": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("invite-users-button").click(); await p.getByTestId("link-choice-invite").click(); await p.getByTestId("invite-overlay").waitFor(); }},
    "users-link-choice": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("invite-users-button").click(); await p.getByTestId("link-choice-overlay").waitFor(); }},
    "users-recover-pick": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("invite-users-button").click(); await p.getByTestId("link-choice-recover").click(); await p.getByTestId("recovery-user-select").waitFor(); }},
    "users-recover-link": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("invite-users-button").click(); await p.getByTestId("link-choice-recover").click(); await p.getByTestId("recovery-user-select").selectOption({label: "alice"}); await p.getByTestId("recovery-create").click(); await p.getByTestId("user-link").waitFor(); }},
    "users-approve-dialog": {steps: async (p) => { await nav(p, "users"); await p.getByTestId("user-approve-7").click(); await p.getByTestId("approve-overlay").waitFor(); }},
    "users-you": {steps: async (p) => { await nav(p, "users"); await tab(p, "users-tab-you"); await p.getByText("YubiKey 5C").first().waitFor(); }},
    "sessions": {steps: async (p) => { await nav(p, "sessions"); await p.getByTestId("agent-session-list").waitFor(); await p.locator("[data-testid^='agent-link-row-']").first().waitFor(); }},
    "dialog-agent-link": {steps: async (p) => {
        await nav(p, "sessions");
        await p.getByTestId("agent-link-open").click();
        await p.getByTestId("agent-link-overlay").waitFor();
    }},
    "dialog-agent-link-created": {steps: async (p) => {
        await nav(p, "sessions");
        await p.getByTestId("agent-link-open").click();
        await p.getByTestId("agent-link-label-input").fill("build agent");
        await p.getByTestId("agent-link-create").click();
        await p.getByTestId("agent-link-url").waitFor();
    }},
    "sessions-user": {steps: async (p) => {
        await nav(p, "sessions");
        await p.getByTestId("sessions-tab-user").or(p.getByRole("tab", {name: /User sessions/})).first().click();
        await p.getByTestId("user-session-list").waitFor();
    }},
    "spaces": {steps: async (p) => { await nav(p, "spaces"); await p.locator("[data-testid^='space-row-']").first().waitFor(); }},
    "spaces-domain": {steps: async (p) => { await nav(p, "spaces"); await tab(p, "spaces-tab-domain-policies"); await p.getByTestId("domain-policy-row-1").waitFor(); }},
    "dialog-add-space": {steps: async (p) => {
        await nav(p, "spaces");
        await p.getByRole("button", {name: "Add space"}).first().click();
        await p.waitForTimeout(300);
    }},
    "policies": {steps: async (p) => { await nav(p, "policies"); await p.getByTestId("network-policy-row-1").waitFor(); }},
    "dialog-network-policy": {steps: async (p) => { await nav(p, "policies"); await p.getByTestId("network-policy-add").click(); await p.getByTestId("network-policy-editor").waitFor(); }},
    "cluster": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid^='machine-row-']").first().waitFor();
        await p.locator("[data-testid='node-disk'][data-state='loaded']").first().waitFor();
    }},
    "cluster-disk-loading": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid='node-disk'][data-state='loading']").first().waitFor();
    }},
    "cluster-inspector": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid^='machine-row-']", {hasText: "worker-a"}).first().click();
        await p.getByTestId("node-inspector").waitFor();
        await p.getByTestId("node-inspector-disk-data").waitFor();
    }},
    "cluster-inspector-gpus": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid^='machine-row-']", {hasText: "worker-b"}).first().click();
        await p.getByTestId("node-inspector").waitFor();
        await p.getByTestId("node-inspector-gpus").waitFor();
    }},
    "dialog-node-software": {steps: async (p) => {
        await nav(p, "cluster");
        await p.getByTestId("node-software-open").click();
        await p.getByRole("dialog", {name: "Upgrade the OpenDeploy version of the nodes"}).waitFor();
    }},
    "cluster-profiles": {steps: async (p) => { await nav(p, "cluster"); await tab(p, "nodes-tab-profiles"); await p.getByTestId("node-profile-row-keys-only").waitFor(); }},
    "cluster-profile-editor": {steps: async (p) => {
        await nav(p, "cluster");
        await tab(p, "nodes-tab-profiles");
        await p.getByTestId("node-profile-edit-keys-only").click();
        await p.getByTestId("node-profile-editor").waitFor();
    }},
    "cluster-profile-new": {steps: async (p) => {
        await nav(p, "cluster");
        await tab(p, "nodes-tab-profiles");
        await p.getByTestId("node-profile-edit-keys-only").click();
        await p.getByTestId("node-profile-editor").waitFor();
        await tab(p, "nodes-tab-profiles");
        await p.getByTestId("node-profile-add").click();
        await p.getByTestId("nodes-tab-profile-new-1").waitFor();
    }},
    "cluster-inspector-profile-failed": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid^='machine-row-']", {hasText: "worker-b"}).first().click();
        await p.getByTestId("node-inspector-profile-state").waitFor();
        await p.getByTestId("node-inspector-profile-state").scrollIntoViewIfNeeded();
    }},
    "cluster-inspector-profile-missing": {steps: async (p) => {
        await nav(p, "cluster");
        await p.locator("[data-testid^='machine-row-']", {hasText: "worker-a"}).first().click();
        await p.getByTestId("node-inspector-profile-state").waitFor();
        await p.getByTestId("node-inspector-profile-state").scrollIntoViewIfNeeded();
    }},
    "cluster-access": {steps: async (p) => { await nav(p, "cluster"); await tab(p, "nodes-tab-access"); await p.getByTestId("node-access-policy-row-1").waitFor(); }},
    "dialog-node-access-policy": {steps: async (p) => {
        await nav(p, "cluster");
        await tab(p, "nodes-tab-access");
        await p.getByTestId("node-access-policy-edit-4").click();
        await p.getByTestId("node-access-policy-editor").waitFor();
    }},
    "cluster-enrollments": {steps: async (p) => { await nav(p, "cluster"); await tab(p, "nodes-tab-enrollments"); await p.locator("[data-testid^='enrollment-request-']").first().waitFor(); await p.locator("[data-testid^='node-invite-row-']").first().waitFor(); await noLoading(p); }},
    "dialog-node-invite": {steps: async (p) => {
        await nav(p, "cluster");
        await tab(p, "nodes-tab-enrollments");
        await p.getByTestId("node-invite-open").click();
        await p.getByTestId("node-invite-overlay").waitFor();
    }},
    "dialog-node-invite-created": {steps: async (p) => {
        await nav(p, "cluster");
        await tab(p, "nodes-tab-enrollments");
        await p.getByTestId("node-invite-open").click();
        await p.getByTestId("node-invite-label-input").fill("rack 5");
        await p.getByTestId("node-invite-create").click();
        await p.getByTestId("node-invite-command").waitFor();
    }},
    "state": {steps: async (p) => { await nav(p, "state"); await p.getByTestId("state-bars-chart").waitFor(); }},
    "state-replication": {steps: async (p) => { await nav(p, "state"); await tab(p, "state-tab-replication"); await p.getByTestId("backup-replication-status").waitFor(); }},
    "settings": {steps: async (p) => { await nav(p, "settings"); await p.getByTestId("settings-page").waitFor(); await p.locator("[data-testid^='setting-row-']").first().waitFor(); }},
    "settings-migration": {steps: async (p) => {
        await nav(p, "settings");
        await p.getByTestId("migration-summary").scrollIntoViewIfNeeded();
        await p.getByTestId("migration-blockers").waitFor();
    }},
    "settings-migration-prepared": {steps: async (p) => {
        await nav(p, "settings");
        await p.getByTestId("migration-summary").scrollIntoViewIfNeeded();
        await p.getByTestId("migration-root-key").fill("AAAAA-BBBBB-CCCCC");
        await p.getByTestId("migration-prepare").click();
        await p.getByTestId("migration-root-prepared").waitFor();
    }},
    "shell-stream-card": {clip: (w, h) => ({x: 0, y: h - 300, width: 520, height: 300}), steps: async (p) => {
        await p.getByTestId("stream-status").hover();
        await p.getByTestId("stream-status-card").waitFor();
        await p.waitForTimeout(300);
    }},
    "shell-theme-menu": {steps: async (p) => {
        await p.getByTestId("theme-button").click();
        await p.getByTestId("theme-menu").waitFor();
    }},
    "space-filter": {steps: async (p) => {
        await statusRow(p, "billing-cron").waitFor();
        await p.getByTestId("deployments-space-filter").click();
        await p.getByTestId("deployments-space-filter-menu").waitFor();
        await p.getByTestId("deployments-space-filter-row-2").hover();
    }},
    "space-filter-presets": {steps: async (p) => {
        await statusRow(p, "billing-cron").waitFor();
        const id = "deployments-space-filter";
        const save = async (name) => {
            await p.getByTestId(`${id}-preset-add`).click();
            await p.getByTestId(`${id}-preset-name`).fill(name);
            await p.getByTestId(`${id}-preset-save`).click();
        };
        await p.getByTestId(id).click();
        await p.getByTestId(`${id}-row-2`).hover();
        await p.getByTestId(`${id}-only-2`).click();
        await save("prod only");
        await p.getByTestId(`${id}-row-3`).click();
        await save("prod + staging");
        await p.getByTestId(`${id}-all`).click();
        await save("everything");
        await p.locator(`[data-testid='${id}-preset'][data-preset='prod + staging']`).click();
        await p.getByTestId(`${id}-row-1`).click();
        await p.getByTestId(`${id}-preset-add`).click();
        await p.getByTestId(`${id}-preset-name`).fill("prod + st");
    }},
    "space-filter-search": {steps: async (p) => {
        await nav(p, "secrets");
        await p.getByText("session_signing_key").first().waitFor();
        await p.getByTestId("secrets-space-filter").click();
        await p.getByTestId("secrets-space-filter-search").fill("st");
    }},
    "login": {view: "login", steps: async (p) => { await p.getByRole("button", {name: /sign in/i}).first().waitFor(); await noLoading(p); }},
    "root-key": {view: "rootKey", steps: async (p) => { await p.getByTestId("root-key-input").waitFor(); }},
    "root-key-choose": {view: "rootKey", steps: async (p) => { await p.getByTestId("root-key-input").fill("fixture"); await p.getByTestId("root-key-continue").click(); await p.getByTestId("root-key-choose-create").waitFor(); }},
    "invite-landing": {view: "invite", steps: async (p) => { await p.getByTestId("landing-name-input").waitFor(); }},
    "recover-landing": {view: "recover", steps: async (p) => { await p.getByTestId("landing-recovery-intro").waitFor(); }},
};

const portOpenOn = (port, host) => new Promise((resolve) => {
    const socket = net.connect({port, host});
    socket.once("connect", () => { socket.destroy(); resolve(true); });
    socket.once("error", () => resolve(false));
});
const portOpen = async (port) => (await portOpenOn(port, "127.0.0.1")) || (await portOpenOn(port, "::1"));

const stopVite = (child) => {
    try { process.kill(-child.pid, "SIGTERM"); } catch { child.kill("SIGTERM"); }
};

const startVite = async (port) => {
    if (await portOpen(port)) return null;
    const child = spawn("pnpm", ["exec", "vite", "--port", String(port), "--strictPort"], {cwd: frontend, stdio: ["ignore", "pipe", "pipe"], detached: true});
    let output = "";
    child.stdout.on("data", (d) => { output += d; });
    child.stderr.on("data", (d) => { output += d; });
    for (let i = 0; i < 120; i++) {
        if (child.exitCode != null) throw new Error(`vite exited early:\n${output}`);
        if (await portOpen(port)) return child;
        await new Promise((r) => setTimeout(r, 250));
    }
    stopVite(child);
    throw new Error(`vite did not start on port ${port}:\n${output}`);
};

const themes = args.theme === "all" ? THEMES : args.theme.split(",");
for (const theme of themes) if (!THEMES.includes(theme)) throw new Error(`unknown theme ${theme}`);
const names = args.shots ? args.shots.split(",").map((s) => s.trim()).filter(Boolean) : Object.keys(SHOTS);
for (const name of names) if (!SHOTS[name]) throw new Error(`unknown shot ${name}; known: ${Object.keys(SHOTS).join(", ")}`);

const vite = await startVite(args.port);
const base = `http://localhost:${args.port}/fixtures/app/index.html`;
const browser = await chromium.launch();
const results = [];

try {
    for (const theme of themes) {
        const dir = path.join(args.out, theme);
        await mkdir(dir, {recursive: true});
        for (const name of names) {
            const shot = SHOTS[name];
            const context = await browser.newContext({viewport: {width: args.width, height: args.height}, deviceScaleFactor: args.scale});
            await context.addInitScript((t) => {
                try { localStorage.setItem("opsagent_theme", t); } catch {}
                if (document.documentElement) document.documentElement.dataset.theme = t;
                else document.addEventListener("readystatechange", () => { document.documentElement.dataset.theme = t; }, {once: true});
            }, theme);
            // Vite reloads the page whenever a source file is saved; a mocked
            // socket keeps a shot from being taken mid-reload.
            await context.routeWebSocket(/.*/, () => {});
            const page = await context.newPage();
            page.setDefaultTimeout(10000);
            const problems = [];
            page.on("console", (msg) => { if (msg.type() === "error") problems.push(msg.text()); });
            page.on("pageerror", (err) => problems.push(`pageerror: ${err.message}`));
            const file = path.join(dir, `${name}.png`);
            try {
                await page.goto(`${base}?view=${shot.view || "app"}&chrome=0`, {waitUntil: "load"});
                await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
                if ((shot.view || "app") === "app") {
                    await page.getByTestId("nav-status").waitFor({timeout: 15000});
                    await page.waitForFunction(() => /healthy|connected/i.test(document.querySelector("[data-testid='stream-status']")?.innerText || document.body.innerText), null, {timeout: 8000}).catch(() => {});
                }
                await shot.steps(page);
                await noLoading(page);
                await page.mouse.move(args.width - 2, 2).catch(() => {});
                if (name === "shell-stream-card") await page.getByTestId("stream-status").hover();
                await page.waitForTimeout(250);
                await page.screenshot({path: file, ...(shot.clip ? {clip: shot.clip(args.width, args.height)} : {})});
                results.push({theme, name, ok: true, file, problems});
            } catch (e) {
                await page.screenshot({path: file}).catch(() => {});
                results.push({theme, name, ok: false, file, error: e.message.split("\n")[0], problems});
            } finally {
                await context.close();
            }
        }
    }
} finally {
    await browser.close();
    if (vite) stopVite(vite);
}

let failed = 0;
for (const r of results) {
    if (!r.ok) failed++;
    console.log(`${r.ok ? "ok  " : "FAIL"} ${r.theme}/${r.name}${r.ok ? "" : `  ${r.error}`}`);
    for (const problem of [...new Set(r.problems)]) console.log(`       console: ${problem}`);
}
console.log(`\n${results.length - failed}/${results.length} shots written to ${args.out}`);
process.exit(failed ? 1 : 0);
