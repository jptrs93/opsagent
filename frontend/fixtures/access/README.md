# Users & access preview

Run `pnpm dev:access` from `frontend/`. Open `/fixtures/access/` on the local
Vite server. The fixture mounts the existing dashboard sidebar and
[Users & access page](../../src/pages/users.js). It supplies the
[new overlay viewers and editors](../../src/access/overlays.js) and a local
store of example grants, grant templates and their recipients. Edits persist
in this browser. Load `/fixtures/access/#reset` in a fresh tab to restore
the sample data.

Each summary counts distinct resource and permission pairs separately for
allows and denies. Repeating a permission for another space or agent session
does not increase the count. Space coverage combines the scopes of all rules.
A template with unbound inputs shows **Variable scope**. Click a summary to
inspect the full grant or template.

## Permission badges

Every viewer and the preview of an editor show the decisions as badges. A
badge is one permission: a tick or a ban symbol, the permission name, the
spaces it holds in and a robot when it also applies to agent sessions. A
robot marked **only** means it applies to agent sessions alone. A badge with
no space holds across the cluster. **all spaces** includes spaces created
later, and **not production** names a space where another badge decides. An
outlined chip names a specific deployment or service account. An input such
as `$spaces` stays a chip until a grant binds it.

The badges wrap from left to right in the order of the permission names.
The row above them narrows what is shown. The search box filters by
permission, space or target name. **Agents only** keeps the decisions that
apply to an agent session. **Group by space** puts the same badges under
**Cluster-wide**, **All spaces** and each named space.

## Permission explanations

Use the information button beside a permission in **Add rule** to read what
it allows and how it can be scoped. Follow a linked permission to read its
definition, then use **Back** to return without changing your selections.

Click a badge in the preview or a breakdown to see its actual scope. A
template shows inputs such as `$spaces`. A grant shows the bound spaces or
the specific deployments or service accounts. For a user, the explanation
shows the user and agent decisions side by side, with links to the grants
that contributed to each. On small screens, closing the explanation returns
to the badges.

Try adding `deployment.delete` on one deployment. Saving is allowed even
when the draft lacks `deployment.view`. Add a view rule for the deployment’s
space and the warning clears. Try allowing agents to delete while allowing
only people to view. The remaining warning applies to agents. A separate
grant can supply a missing permission. A matching deny takes precedence.

Prerequisite checks compare permissions for the same targets. The panel
describes other checks that depend on the proposed operation, such as the
host features of a deployment. The engine checks the submitted operation.

The title of a grant breakdown is a sentence: the label, what the grant
gives and to whom (`web_releases grants release_manager to Lena Park and
Marcus Reed`). A name in it opens the permissions of that user or service
account. More than three recipients read as a count. In a breakdown of a user or a service
account, select one or more grants to highlight the badges they contribute,
and turn on **Show sources** to read which grant decides each one.

## Add a rule

Open `/fixtures/access/?open=grant` or `/fixtures/access/?open=template`,
or `/fixtures/access/?open=rule` to start in the rule dialog of a new
template. **Add rule** opens a dialog that starts from the permissions.

1. **Permissions.** Type in the search box to filter the 38 permissions by
   id, by word or by resource (`logs`, `secret.reveal`, `nodes`). Enter picks
   the outlined result, the arrow keys move it, and Backspace in an empty box
   removes the last pick. Choose **Allow** or **Deny** and whether agent
   sessions are included.
2. **Scope.** For deployments choose spaces or specific deployments.
3. **Targets.** Pick the spaces, deployments or accounts. A space scope
   can also cover all spaces. Use a separate deny for an exception.
   In a template you can ask for the targets at grant time.

A step that does not apply to the picked permissions is not shown.
Permissions of several resources become one rule per resource with the same
effect and scope. Click a rule in the editor to change it. **Cancel** or
Escape discards that edit, including changes to shared input names.

## Use a grant template

A grant holds rules of its own or one grant template, never both. A new
grant offers **Add rule** and **Use template** side by side. **Use
template** opens a dialog of the same form as the rule dialog.

1. **Template.** Search the grant templates and choose one. Each shows its
   counts and the inputs it asks for. Selecting a template keeps the list
   open. Click **Continue** to choose inputs, or **Use template** to apply
   a template with no inputs.
2. **One step per input** lets you choose values of the declared kind.
   A template with no input has no further step.

The editor then shows the template as one row with what each input is bound
to. Click the row to change it, or remove it to return to the two buttons.
**Use template** in the breakdown of a template opens a new grant at the
first input. The editor keeps its size through all of this.

## Pick users, spaces and deployments

In **New grant**, choose **Users** or **Service accounts**. The search box
and selection count stay visible while the list of names scrolls. Filtering
keeps your selections. Switching back to a recipient type restores its
selections. Only the active type receives the grant. Existing grants for
**All users** still let you edit their exclusions.

Rule scopes and template inputs use tiles. More than eight choices bring
up a search box with the selections shown as chips. The picker shows the
first 30 matches and a count of the rest. Enter picks the first match and
Backspace in an empty box removes the last chip.

Open `/fixtures/access/?scale=300&open=grant` to try it with 300 users and
60 deployments. A scaled preview keeps its own stored data. Add `#reset` to
restore it.

The name of a grant is its **Label**. It is optional, it is the last field
of the editor and the third column of the Grants tab. A grant reads as who
receives it and what it gives.

## Try these cases

- Click **Lena Park** on the Users tab. In production,
  `deployment.view_logs` is denied. Turn on **Group by space** and **Show
  sources** to see which grant overrides the other. Select the grants with
  the labels **web_releases** and **dev_admins**. The highlights change
  while the denial in production stays in effect. Disabled grants appear in
  the list but contribute nothing to effective permissions.
- Open **Grant templates → New grant template**. Name it `incident_reader`.
  Choose **Add rule**, search `deployment.view` and pick both results.
  Under **Spaces**, choose **Ask at grant time**. Add another rule for
  `secret.view` and choose **Ask at grant time** again to reuse `$spaces`.
  Save and open the template, choose **Use template**, bind the spaces and
  pick users.
- Under **Grants → New grant**, add a rule with `secret.view` and one with
  `secret.reveal`. Add a rule that denies a permission and tick **Only deny
  agent sessions**. Search for a user and select them, then clear the
  search and select another user.
- Edit the template **on_call** to see the deployment input `$services`.
  Inspect **Sam Patel** to see the named deployments under production. A
  rule naming exact targets cannot create another.
- Inspect the existing lock on your own cluster admin grant. Duplicate a
  built-in template to change its rules. Edit a linked custom template to
  see the affected grants.

## Boundaries

The preview uses a browser editing model that mirrors
the scopes and permissions of [the specification](../../../datamodel/entities/core/authz.dm).
The built-ins and examples are in [data.js](data.js). Users and service
accounts show the combined decisions of enabled grants. A rule summary
shows a single source. In this sample all users are active. The demo only
saves grant and template changes. Account management, invite issuance and
recovery need a connected primary.

The connected Go UI uses the same editor and converts its records through
[the browser bindings](../../src/access/records.js). The fixture runs without
a primary. Only the engine authorizes an operation.

Run `node --test src/access/*.test.js` in `frontend/` to check permission
names against the spec and exercise the example decisions.
