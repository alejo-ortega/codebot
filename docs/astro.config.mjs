import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  base: process.env.DOCS_BASE || '/',
  integrations: [starlight({
    title: 'codebot',
    customCss: ['./src/style.css'],
    sidebar: [
      { label: 'Get started', items: ['quickstart', 'skill'] },
      { label: 'Reference', items: ['languages', 'commands', 'storage'] },
    ],
  })],
});
