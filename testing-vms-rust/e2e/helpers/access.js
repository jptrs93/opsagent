import {expect} from '@playwright/test';

export const accessEditor = (page, name = 'New grant') => page.getByRole('dialog', {name, exact: true});

export async function chooseTemplate(page, name, space) {
  const editor = accessEditor(page);
  await editor.getByRole('button', {name: 'Use template'}).click();
  const picker = accessEditor(page, 'Use a grant template');
  await picker.getByRole('button').filter({has: page.getByText(name, {exact: true})}).click();
  if (space) {
    await picker.getByRole('button', {name: 'Continue'}).click();
    await picker.getByRole('checkbox', {name: space, exact: true}).click();
  }
  await picker.getByRole('button', {name: 'Use template', exact: true}).click();
  await expect(picker).toBeHidden();
}

export async function startRule(page, editor, ...permissions) {
  await editor.getByRole('button', {name: 'Add rule', exact: true}).click();
  const rule = accessEditor(page, 'Add rule');
  for (const permission of permissions) {
    await rule.getByRole('searchbox').fill(permission);
    await rule.getByText(permission, {exact: true}).click();
  }
  return rule;
}
