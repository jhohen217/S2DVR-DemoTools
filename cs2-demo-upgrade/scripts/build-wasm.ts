import { resolve } from 'node:path';

import { $ } from 'bun';

const root = resolve(import.meta.dir, '..');

const cargo = Bun.TOML.parse(await Bun.file(resolve(root, 'crates/wasm/Cargo.toml')).text()) as {
	package: { name: string };
};

const pkg = cargo.package.name;
const target = 'wasm32-unknown-unknown';
const profile = 'wasm-release';
const targetDir = Bun.env.CARGO_TARGET_DIR ?? resolve(root, '..', 'target');
const wasm = `${targetDir}/${target}/${profile}/${pkg.replaceAll('-', '_')}.wasm`;

const installedTargets = (await $`rustup target list --installed`.text()).trim().split(/\r?\n/);
if (!installedTargets.includes(target)) await $`rustup target add ${target}`;

if (!Bun.which('wasm-bindgen')) {
	const lock = Bun.TOML.parse(await Bun.file(resolve(root, '..', 'Cargo.lock')).text()) as {
		package: { name: string; version: string }[];
	};
	const version = lock.package.find((p) => p.name === 'wasm-bindgen')?.version;
	await (version
		? $`cargo install --locked wasm-bindgen-cli --version ${version}`
		: $`cargo install --locked wasm-bindgen-cli`);
}

await $`cargo build --locked --profile ${profile} --target ${target} -p ${pkg}`.cwd(root);
await $`wasm-bindgen --target web --out-dir web/pkg ${wasm}`.cwd(root);
await $`bun run build`.cwd(resolve(root, 'web'));
