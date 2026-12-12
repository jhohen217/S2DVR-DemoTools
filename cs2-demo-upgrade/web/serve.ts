import { existsSync } from 'node:fs';
import { resolve, sep } from 'node:path';

const root = resolve(import.meta.dir, 'dist');
if (!existsSync(root)) throw new Error('web/dist not found; run the web build first');

const server = Bun.serve({
	port: Number(Bun.env.PORT ?? 8080),
	async fetch(request) {
		let path: string;
		try {
			path = decodeURIComponent(new URL(request.url).pathname);
		} catch {
			return new Response('Bad request', { status: 400 });
		}

		const target = path.endsWith('/') ? `${path}index.html` : path;
		const filePath = resolve(root, `.${target}`);
		if (filePath !== root && !filePath.startsWith(root + sep)) {
			return new Response('Not found', { status: 404 });
		}

		const file = Bun.file(filePath);
		if (!(await file.exists())) {
			return new Response('Not found', { status: 404 });
		}

		const cache = path.startsWith('/assets/') ? 'public, max-age=31536000, immutable' : 'no-cache';
		return new Response(file, { headers: { 'Cache-Control': cache } });
	},
});

console.log(`http://localhost:${server.port}`);
