// The Network page: the hostnames the cluster publishes and the allow rules
// for traffic between spaces. An ingress is edited in a tab of its own.
import van from "vanjs-core";
import {ingressEditor, ingressesPanel} from "./ingresses.js";
import {networkPoliciesPage} from "./networkPolicies.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {editIcon, plusIcon} from "../lib/icons.js";
import {ingressesS, networkPoliciesS} from "../state/deployments.js";

const {div} = van.tags;

const INGRESS = "ingress";
const POLICIES = "policies";

export function networkPage() {
    const activeTab = van.state(INGRESS);
    const panelsHost = div({class: "page-body"});

    // One closable tab for each ingress being edited or made. Its panel stays
    // mounted while hidden, so the code survives a switch of tabs.
    const editorTabs = van.state([]);
    const editorTabId = (id) => `ingress-${id}`;
    let nextNewTab = 1;

    const removeEditorTab = (tab) => {
        const index = editorTabs.val.indexOf(tab);
        tab.panel.remove();
        editorTabs.val = editorTabs.val.filter((item) => item !== tab);
        if (activeTab.val === tab.id) {
            const neighbour = editorTabs.val[index] || editorTabs.val[index - 1];
            activeTab.val = neighbour ? neighbour.id : INGRESS;
        }
    };

    // The close of a tab asks before dropping a change. Cancel and a write
    // close without asking.
    const closeEditorTab = (id, {confirmDirty = true} = {}) => {
        const tab = editorTabs.val.find((item) => item.id === id);
        if (!tab) return;
        if (confirmDirty && tab.dirty.val && !window.confirm(`Discard unsaved changes to ${tab.title}?`)) return;
        removeEditorTab(tab);
    };

    const openEditorTab = (ingress) => {
        const id = ingress ? editorTabId(ingress.id) : `ingress-new-${nextNewTab++}`;
        if (editorTabs.val.some((item) => item.id === id)) {
            activeTab.val = id;
            return;
        }
        const dirty = van.state(false);
        const content = ingressEditor({ingress, dirty, onClose: () => closeEditorTab(id, {confirmDirty: false})});
        const panel = tabPanel(activeTab, id, content);
        panelsHost.append(panel);
        editorTabs.val = [...editorTabs.val, {id, title: ingress ? ingress.hostname : "New ingress", create: !ingress, dirty, panel}];
        activeTab.val = id;
    };

    const strip = tabStrip({label: "Network"},
        tabButton({id: INGRESS, activeTab, title: "Ingress", testid: `network-tab-${INGRESS}`, count: () => String(ingressesS.val.length)}),
        tabButton({id: POLICIES, activeTab, title: "Policies", testid: `network-tab-${POLICIES}`, count: () => String(networkPoliciesS.val.length)}),
        () => div({class: "contents"}, ...editorTabs.val.map((item) => tabButton({
            id: item.id,
            activeTab,
            title: item.title,
            testid: `network-tab-${item.id}`,
            icon: item.create ? plusIcon : editIcon,
            mono: !item.create,
            deep: true,
            dirty: item.dirty,
            dirtyTestid: "network-tab-dirty",
            onClose: () => closeEditorTab(item.id),
        }))),
    );

    van.add(panelsHost,
        tabPanel(activeTab, INGRESS, ingressesPanel({
            onEdit: openEditorTab,
            onDeleted: (id) => closeEditorTab(editorTabId(id), {confirmDirty: false}),
        })),
        tabPanel(activeTab, POLICIES, div({class: "flex h-full min-h-0 flex-col overflow-hidden"}, networkPoliciesPage())));

    return div({class: "page", "data-testid": "network-page"}, strip, panelsHost);
}
