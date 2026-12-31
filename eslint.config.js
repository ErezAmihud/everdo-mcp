import { configs, plugins } from 'eslint-config-airbnb-extended';
import prettier from 'eslint-config-prettier/flat';

export default [
  { ignores: ['dist', 'data'] },
  plugins.stylistic,
  plugins.importX,
  plugins.typescriptEslint,
  ...configs.base.recommended,
  ...configs.base.typescript,
  prettier,
  {
    rules: {
      // Bun runs the .ts files directly, and tsc already checks that imports resolve.
      'import-x/extensions': 'off',
      'import-x/no-unresolved': 'off',
      'import-x/prefer-default-export': 'off',
      // Polling and driving a window have to happen one step at a time.
      'no-await-in-loop': 'off',
      // stdout belongs to the MCP protocol.
      'no-console': ['error', { allow: ['error'] }],
      '@typescript-eslint/no-use-before-define': ['error', { functions: false }],
    },
  },
];
