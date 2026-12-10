import { defineConfig, defineDocs } from 'fumadocs-mdx/config';
import {
  type RehypeCodeOptions,
  rehypeCodeDefaultOptions,
} from 'fumadocs-core/mdx-plugins';
import grammar from '../../editors/vscode/syntax/ram.tmLanguage.json';

type Language = NonNullable<RehypeCodeOptions['langs']>[number];

// The editor's grammar, so the docs color `ram` blocks the way VS Code does
// before the language server starts. The JSON's inferred type is wider than
// a grammar's, so it needs the cast.
const ram = { ...grammar, name: 'ram' } as Language;

export const docs = defineDocs({
  dir: 'content/docs',
});

export default defineConfig({
  mdxOptions: {
    rehypeCodeOptions: {
      ...rehypeCodeDefaultOptions,
      langs: [ram],
    },
  },
});
