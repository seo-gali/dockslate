import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

test('table rows preserve input, filter order, stable numeric sorting and missing values', () => {
  const compiled = ts.transpileModule(fs.readFileSync('src/TableRows.tsx', 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const exports = {};
  let controls;
  const react = { useState: () => [controls.shift()], useMemo: create => create() };
  vm.runInNewContext(compiled, { exports, require: name => name === 'react' ? react : { getLocale: () => 'en' } });

  const columns = [null, { value: row => row.status }, { value: row => row.value }];
  const pairs = [['running', 12], ['stopped', 2], ['running', null], ['running', NaN], ['stopped', 12]];
  for (const first of pairs) for (const second of pairs) for (const third of pairs) {
    const input = Object.freeze([first, second, third].map(([status, value]) => Object.freeze({ status, value })));
    for (const status of ['', 'running', 'stopped', 'missing']) {
      for (const direction of [null, 'ascending', 'descending']) {
        controls = [direction && { index: 2, descending: direction === 'descending' }, { 1: status }];
        const { rows } = exports.useTableRows(input, columns);
        const matching = input.filter(row => !status || row.status === status);
        const expected = !direction ? matching : [
          ...matching.filter(row => Number.isFinite(row.value)).sort((left, right) => direction === 'ascending' ? left.value - right.value : right.value - left.value),
          ...matching.filter(row => !Number.isFinite(row.value)),
        ];
        assert.deepEqual(Array.from(rows), expected);
        if (!status && !direction) assert.equal(rows, input);
      }
    }
  }
});
