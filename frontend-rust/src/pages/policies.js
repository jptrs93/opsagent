import van from "vanjs-core";
import {networkPoliciesPage} from "./networkPolicies.js";
import {tabButton, tabStrip} from "../components/tabs.js";

const {div} = van.tags;

export function policiesPage() {
    const tab = van.state("network");

    return div(
        {class: "page"},
        tabStrip({label: "Network policies"},
            tabButton({id: "network", activeTab: tab, title: "Network policies", testid: "policies-tab-network"}),
        ),
        div({class: "page-body flex flex-col overflow-hidden"}, networkPoliciesPage()),
    );
}
