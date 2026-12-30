import js from '@eslint/js';
import svelte from 'eslint-plugin-svelte';
import globals from 'globals';
import ts from 'typescript-eslint';

export default ts.config(
	{ ignores: ['build/', '.svelte-kit/', 'src/lib/api/types.ts'] },
	js.configs.recommended,
	...ts.configs.recommended,
	...svelte.configs.recommended,
	{ languageOptions: { globals: { ...globals.browser, ...globals.node } } },
	{ files: ['**/*.svelte', '**/*.svelte.ts'], languageOptions: { parserOptions: { parser: ts.parser } } },
	{
		rules: {
			'no-undef': 'off',
			// Device output ends up in the page, so nothing may be rendered as HTML.
			'svelte/no-at-html-tags': 'error',
			// PRISM is always served from the root, never from a folder of a site.
			'svelte/no-navigation-without-resolve': 'off',
			// Maps are built inside `$derived` and not changed after that.
			'svelte/prefer-svelte-reactivity': 'off',
			// Svelte drops white space at the edge of a block; `{' '}` keeps it.
			'svelte/no-useless-mustaches': 'off',
			'@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }]
		}
	}
);
