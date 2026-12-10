/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { settingGroups } from './setting-groups.ts';

Deno.test('settings are grouped by their sub-tab, then their section, in the order written', () => {
  const params = [
    { tab: 'Wave', section: 'Wave' },
    { tab: 'Wave', section: 'Dots' },
    { tab: 'Panel', section: 'Rows' },
    { tab: 'Wave', section: 'Wave' },
  ];
  assertEquals(settingGroups(params, [0, 1, 2, 3]), [
    { tab: 'Wave', sections: [{ name: 'Wave', items: [0, 3] }, { name: 'Dots', items: [1] }] },
    { tab: 'Panel', sections: [{ name: 'Rows', items: [2] }] },
  ]);
});

Deno.test('a script naming no tabs or sections is one plain list', () => {
  assertEquals(settingGroups([{}, {}], [1, 0]), [{ tab: '', sections: [{ name: '', items: [1, 0] }] }]);
  assertEquals(settingGroups([], []), []);
});
