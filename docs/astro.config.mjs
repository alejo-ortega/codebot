import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import markdown from './src/markdown.ts';

export default defineConfig({
  site: 'https://codebot.alejo-ortega.xyz',
  base: process.env.DOCS_BASE || '/',
  integrations: [starlight({
    title: 'codebot',
    social: [
      { icon: 'github', label: 'GitHub', href: 'https://github.com/alejo-ortega/codebot' },
      { icon: 'heart', label: 'Sponsor', href: 'https://github.com/sponsors/alejo-ortega' },
    ],
    expressiveCode: { styleOverrides: { borderRadius: '.6rem', borderColor: 'var(--line)', codeFontSize: '.84rem', frames: { shadowColor: 'transparent' } } },
    editLink: { baseUrl: 'https://github.com/alejo-ortega/codebot/edit/main/docs/' },
    components: {
      Footer: './src/Footer.astro',
      Hero: './src/landing/Hero.astro',
      SocialIcons: './src/SocialIcons.astro',
      PageTitle: './src/PageTitle.astro',
    },
    locales: {
      root: { label: 'English', lang: 'en' },
      es: { label: 'Español', lang: 'es' },
      zh: { label: '简体中文', lang: 'zh-CN' },
    },
    routeMiddleware: './src/hero-links.ts',
    customCss: ['./src/style.css'],
    sidebar: [
      {
        label: 'For agents',
        translations: { es: 'Para agentes', 'zh-CN': '智能体' },
        items: ['skill', 'quickstart'],
      },
      {
        label: 'Reference',
        translations: { es: 'Referencia', 'zh-CN': '参考' },
        items: ['commands', 'languages', 'storage'],
      },
      {
        label: 'Evaluate',
        translations: { es: 'Evaluación', 'zh-CN': '评估' },
        items: ['compare', 'benchmarks'],
      },
    ],
  }), markdown()],
});
