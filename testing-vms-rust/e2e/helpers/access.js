import {expect} from '@playwright/test';

export const accessEditor = (page, name = 'New grant') => page.getByRole('dialog', {name, exact:true});

export async function chooseTemplate(page, name, space) {
  const editor = accessEditor(page);
  if (space) await editor.getByLabel('Scope').selectOption({label:space});
  await editor.getByLabel('Permissions').selectOption({label:name});
}

export async function startRule(page, editor, ...permissions) {
  await editor.getByRole('button', {name:'Add rule',exact:true}).click();
  const rule = editor.getByTestId('grant-rule').last();
  const family = permissions[0].split('.')[0];
  await rule.getByRole('combobox').first().selectOption({label: family.replaceAll('_', ' ')});
  for (const permission of permissions) {
    const [kind, name] = permission.split('.');
    if (kind !== family) throw new Error('A rule must use one permission family');
    await rule.getByRole('checkbox',{name:name.replaceAll('_',' '),exact:true}).check();
  }
  return rule;
}

export async function grantSpaceAdmin(page, name, space) {
  await page.getByTestId('nav-users').click();
  await page.getByRole('button',{name:'Grant access to '+name,exact:true}).click();
  await chooseTemplate(page,'space_admin',space);
  await accessEditor(page).getByRole('button',{name:'Create grant'}).click();
  await expect(accessEditor(page)).toBeHidden();
}

export async function allocateDomains(page, space, hosts) {
  await page.getByTestId('nav-spaces').click();
  await page.getByTestId('spaces-tab-domain-policies').click();
  await page.getByTestId('domain-allocation-add').click();
  const allocation = page.getByRole('dialog', {name: 'Allocate domains'});
  await allocation.getByRole('combobox').selectOption({label: space});
  await allocation.getByLabel('Hostnames and wildcards').fill(hosts.join('\n'));
  await allocation.getByRole('button', {name: 'Save'}).click();
  await expect(allocation).toBeHidden();
  await page.getByTestId('spaces-tab-spaces').click();
}
