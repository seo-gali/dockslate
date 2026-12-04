import assert from 'node:assert/strict';
import test from 'node:test';
import { createContainerActionQueue } from '../../src/container-action-queue.ts';
import { groupVisibleContainers, indexContainers } from '../../src/container-index.ts';

function* sequences(alphabet, length) {
  if (length === 0) {
    yield [];
    return;
  }
  for (const prefix of sequences(alphabet, length - 1))
    for (const item of alphabet) yield [...prefix, item];
}

test('queued actions reserve every member, run in order, and release on success or failure', async () => {
  const targets = [['db'], ['web'], ['db', 'web'], ['web', 'db'], ['db', 'db']];
  for (const input of sequences(targets, 3)) {
    for (const failures of sequences([false, true], input.length)) {
      const expected = [];
      const reserved = new Set();
      const observed = [];
      let state;
      const queue = createContainerActionQueue(next => { state = next; });
      const actions = input.map((ids, index) => {
        if (ids.every(id => !reserved.has(id))) {
          expected.push(index);
          for (const id of ids) reserved.add(id);
        }
        return queue.enqueue(ids, async () => {
          assert.deepEqual([...state.keys()].filter(id => state.get(id) === 'running'), [...new Set(ids)]);
          observed.push(index);
          if (failures[index]) throw Error('fixture operation failed');
        });
      });
      assert.deepEqual([...state], [...reserved].map(id => [id, 'queued']));
      const results = await Promise.allSettled(actions);
      assert.deepEqual(observed, expected);
      assert.deepEqual(results.map(result => result.status), failures.map((fail, index) =>
        fail && expected.includes(index) ? 'rejected' : 'fulfilled'));
      assert.equal(state.size, 0);
    }
  }
});

test('container indexes and visible groups preserve exact project membership and original order', () => {
  const options = [
    { id: 'a', composeProject: 'web' },
    { id: 'a', composeProject: 'db' },
    { id: 'b', composeProject: 'web' },
    { id: 'c', composeProject: null },
    { id: 'd', composeProject: '' },
    { id: 'e', composeProject: '__proto__' },
    { id: 'f', composeProject: 'compose-é' },
    { id: 'g', composeProject: 'compose-e\u0301' },
  ];
  for (let length = 0; length <= 4; length++) {
    for (const input of sequences(options, length)) {
      const { byId, byProject } = indexContainers(input);
      for (const { id } of options) assert.equal(byId.get(id), input.find(container => container.id === id));
      const expectedProjects = [...new Set(input.map(row => row.composeProject ?? ''))].sort((a, b) => a.localeCompare(b));
      const groups = groupVisibleContainers(input);
      assert.deepEqual(groups.map(([project]) => project), expectedProjects);
      for (const [project, members] of groups) {
        assert.deepEqual(members, input.filter(row => (row.composeProject ?? '') === project));
      }
      assert.deepEqual([...byProject.keys()].sort(), expectedProjects.filter(Boolean).sort());
      for (const project of [...expectedProjects.filter(Boolean), 'missing']) {
        const members = byProject.get(project) ?? [];
        assert.deepEqual(members, input.filter(container => container.composeProject === project));
        for (const pending of ['a', 'b', 'c']) {
          assert.equal(members.some(container => container.id === pending),
            input.some(container => container.composeProject === project && container.id === pending));
        }
      }
      assert.equal(byProject.has(''), false);
    }
  }
});
