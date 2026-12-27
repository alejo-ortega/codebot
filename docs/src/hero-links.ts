import { defineRouteMiddleware } from '@astrojs/starlight/route-data';

const base = import.meta.env.BASE_URL.replace(/\/$/, '');

export const onRequest = defineRouteMiddleware(({ locals }, next) => {
  for (const action of locals.starlightRoute.entry.data.hero?.actions ?? []) {
    if (action.link.startsWith('/') && !action.link.startsWith('//')) {
      action.link = base + action.link;
    }
  }
  return next();
});
