/** A script's settings as the dialog shows them: by sub-tab, then section (`tab(…)`, `section(…)`). */
export interface SettingGroup {
  tab: string;
  sections: { name: string; items: number[] }[];
}

/** Parameters by their indexes, in `order`: one tab with one unnamed section where a script names neither. */
export function settingGroups(params: readonly { tab?: string; section?: string }[], order: readonly number[]): SettingGroup[] {
  const groups: SettingGroup[] = [];
  for (const i of order) {
    const [tab, name] = [params[i]?.tab ?? '', params[i]?.section ?? ''];
    let group = groups.find((g) => g.tab === tab);
    if (!group) groups.push((group = { tab, sections: [] }));
    let section = group.sections.find((s) => s.name === name);
    if (!section) group.sections.push((section = { name, items: [] }));
    section.items.push(i);
  }
  return groups;
}
