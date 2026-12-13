import { resolve } from 'node:path';

import { $ } from 'bun';

import { requireEnv } from './shared';

const EXTRACT_REF_BIN = resolve(Bun.env.CARGO_TARGET_DIR ?? '../target', 'release/extract-ref.exe');
const OUT_14089 = resolve('./data/14089_reference.json');
const OUT_14155 = resolve('./data/14155_target.json');

function parseDemoList(raw: string, envName: string, minCount: number): string[] {
	const paths = raw
		.split(',')
		.map((entry) => entry.trim())
		.filter((entry) => entry.length > 0);
	if (paths.length < minCount) {
		throw new Error(
			`Environment variable ${envName} requires at least ${minCount} demo path(s), got ${paths.length}`,
		);
	}
	return paths;
}

async function ensureCompiled(binPath: string): Promise<void> {
	if (await Bun.file(binPath).exists()) {
		return;
	}
	console.log('extract-ref binary not found, building release binary...');
	await $`cargo build --locked --release -p extract-ref`;
	if (!(await Bun.file(binPath).exists())) {
		throw new Error(`extract-ref binary still missing after build: ${binPath}`);
	}
}

async function main(): Promise<void> {
	const demos14089 = parseDemoList(requireEnv('REF_DEMOS_14089'), 'REF_DEMOS_14089', 1);
	const demo14141 = requireEnv('REF_DEMO_14141').trim();
	const demos14155 = parseDemoList(requireEnv('REF_DEMOS_14155'), 'REF_DEMOS_14155', 2);
	for (const demoPath of [...demos14089, demo14141, ...demos14155]) {
		if (!(await Bun.file(demoPath).exists())) {
			throw new Error(`Demo file not found: ${demoPath}`);
		}
	}

	await ensureCompiled(EXTRACT_REF_BIN);
	await $`${EXTRACT_REF_BIN} 14089 ${demos14089} -o ${OUT_14089}`;
	await $`${EXTRACT_REF_BIN} 14155 ${demos14155} --prev-demo ${demo14141} -o ${OUT_14155}`;
}

await main();
