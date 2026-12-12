import { mkdir } from 'node:fs/promises';
import { join, resolve } from 'node:path';

import { $ } from 'bun';
import { type KV3Object, type KV3Value, parseKV3 } from 'keyvalues-tools';

import { requireEnv } from './shared';

const CS2_INSTALLS_FOLDERS = {
	pre14089: '1.40.8.8',
	phase2: '1.41.2.9',
	preAg2: '1.41.4.1',
	ag2: '1.41.5.5',
} as const;

const RESOURCE_ID_SEED = 0xedabcdefn;
const MOVED_PREFIXES = [['characters/models/', 'agents/models/']] as const;
const ENTRY_HEADER_RE = /^\[\d+\/\d+\] (.+)$/;
const DATA_MARKER = '--- Data for block "DATA" ---';
const RERL_NAME_RE = /m_pResourceName\s*=\s*"([^"]+)"/g;
const MANIFEST_REF_EXT_RE = /\.(vmdl|vnmskel|vpcf)$/;
const textEncoder = new TextEncoder();

interface VersionInfo {
	patchVersion: string;
	patchNumber: number;
	clientVersion: string;
	sourceRevision: string;
	versionDate: string;
}

interface Cs2Install {
	name: string;
	vpkPath: string;
	version: VersionInfo;
}

interface RemapEntry {
	oldPath: string;
	newPath: string;
	oldId: string;
	newId: string;
}

interface RemapData {
	paths: RemapEntry[];
	dirs: Record<string, string>;
	knownIds: string[];
}

interface StrippedClip {
	m_nNumFrames?: KV3Value;
	m_flDuration?: KV3Value;
	m_bIsAdditive?: KV3Value;
	m_syncTrack?: { m_syncEvents?: KV3Value };
	m_events?: KV3Value;
	m_rootMotion?: { m_flAverageLinearVelocity?: KV3Value };
}

interface VpkReader {
	list(filters: string, opts?: { ext?: string; allowEmpty?: boolean }): Promise<string[]>;
	readData(filter: string, ext?: string): AsyncGenerator<{ path: string; data: KV3Object }>;
	collect<T>(filter: string, ext: string, pick: (data: KV3Object) => T | null): Promise<Record<string, T>>;
	rerlRefs(filter: string, ext?: string): Promise<Set<string>>;
}

// MurmurHash64B (Bun.hash.murmur64v2 is 64A and does not match CS2).
// https://github.com/advancedfx/advancedfx/blob/main/AfxHookSource2/SceneSystem.cpp#L61
// https://www.ncbi.nlm.nih.gov/IEB/ToolBox/CPP_DOC/lxr/source/src/util/checksum/murmurhash/MurmurHash2.cxx#0140
function murmurHash64B(key: Uint8Array, seed: bigint = RESOURCE_ID_SEED): bigint {
	const m = 0x5bd1e995;
	const r = 24;

	let len = key.length;
	let h1 = (Number(seed & 0xffffffffn) ^ len) >>> 0;
	let h2 = Number((seed >> 32n) & 0xffffffffn) >>> 0;

	const view = new DataView(key.buffer, key.byteOffset, key.byteLength);
	let offset = 0;

	while (len >= 8) {
		let k1 = view.getUint32(offset, true);
		offset += 4;
		k1 = Math.imul(k1, m) >>> 0;
		k1 = (k1 ^ (k1 >>> r)) >>> 0;
		k1 = Math.imul(k1, m) >>> 0;
		h1 = Math.imul(h1, m) >>> 0;
		h1 = (h1 ^ k1) >>> 0;
		len -= 4;

		let k2 = view.getUint32(offset, true);
		offset += 4;
		k2 = Math.imul(k2, m) >>> 0;
		k2 = (k2 ^ (k2 >>> r)) >>> 0;
		k2 = Math.imul(k2, m) >>> 0;
		h2 = Math.imul(h2, m) >>> 0;
		h2 = (h2 ^ k2) >>> 0;
		len -= 4;
	}

	if (len >= 4) {
		let k1 = view.getUint32(offset, true);
		offset += 4;
		k1 = Math.imul(k1, m) >>> 0;
		k1 = (k1 ^ (k1 >>> r)) >>> 0;
		k1 = Math.imul(k1, m) >>> 0;
		h1 = Math.imul(h1, m) >>> 0;
		h1 = (h1 ^ k1) >>> 0;
		len -= 4;
	}

	if (len >= 3) h2 = (h2 ^ ((key[offset + 2] ?? 0) << 16)) >>> 0;
	if (len >= 2) h2 = (h2 ^ ((key[offset + 1] ?? 0) << 8)) >>> 0;
	if (len >= 1) {
		h2 = (h2 ^ (key[offset] ?? 0)) >>> 0;
		h2 = Math.imul(h2, m) >>> 0;
	}

	h1 = (h1 ^ (h2 >>> 18)) >>> 0;
	h1 = Math.imul(h1, m) >>> 0;
	h2 = (h2 ^ (h1 >>> 22)) >>> 0;
	h2 = Math.imul(h2, m) >>> 0;
	h1 = (h1 ^ (h2 >>> 17)) >>> 0;
	h1 = Math.imul(h1, m) >>> 0;
	h2 = (h2 ^ (h1 >>> 19)) >>> 0;
	h2 = Math.imul(h2, m) >>> 0;

	return (BigInt(h1) << 32n) | BigInt(h2);
}

// https://github.com/advancedfx/advancedfx/blob/main/AfxHookSource2/SceneSystem.cpp#L141
function resourceId(path: string): bigint {
	const normalized = path.replaceAll('\\', '/').toLowerCase();
	return murmurHash64B(textEncoder.encode(normalized), RESOURCE_ID_SEED);
}

function stripCompiledSuffix(path: string): string {
	return path.endsWith('_c') ? path.slice(0, -2) : path;
}

function parsePatchNumber(patchVersion: string): number {
	const parts = patchVersion.trim().split('.');
	if (parts.length !== 4 || parts.some((p) => !/^\d+$/.test(p))) {
		throw new Error(`Invalid PatchVersion format: ${JSON.stringify(patchVersion)}`);
	}
	return Number(parts.join(''));
}

function isKV3Object(v: KV3Value | undefined): v is KV3Object {
	return v !== null && typeof v === 'object' && !Array.isArray(v);
}

function sortRecord<T>(record: Record<string, T>): Record<string, T> {
	return Object.fromEntries(
		Object.keys(record)
			.sort()
			.map((key) => [key, record[key]!]),
	);
}

// keyvalues-tools 1.1.0 lacks binary blob (`#[...]`) support and misspells `resource_name` as `resourcename`.
function parseDataKv3(body: string): KV3Object {
	const normalized = body.replace(/#\[[0-9A-Fa-f\s]*\]/g, 'null').replace(/\bresource_name:"/g, 'resource:"');
	const parsed = parseKV3(normalized);
	if (!isKV3Object(parsed)) throw new Error('Expected KV3 root object');
	return parsed;
}

function stripClip(doc: KV3Object): StrippedClip {
	const syncEvents = isKV3Object(doc.m_syncTrack) ? doc.m_syncTrack.m_syncEvents : undefined;
	const avgVelocity = isKV3Object(doc.m_rootMotion) ? doc.m_rootMotion.m_flAverageLinearVelocity : undefined;

	return Object.fromEntries(
		Object.entries({
			m_nNumFrames: doc.m_nNumFrames,
			m_flDuration: doc.m_flDuration,
			m_bIsAdditive: doc.m_bIsAdditive,
			m_syncTrack: syncEvents !== undefined ? { m_syncEvents: syncEvents } : undefined,
			m_events: doc.m_events,
			m_rootMotion: avgVelocity !== undefined ? { m_flAverageLinearVelocity: avgVelocity } : undefined,
		}).filter(([, value]) => value !== undefined),
	) as StrippedClip;
}

function findStringArray(doc: KV3Object, key: string): string[] | null {
	const direct = doc[key];
	if (Array.isArray(direct)) {
		return direct.filter((v): v is string => typeof v === 'string');
	}
	for (const val of Object.values(doc)) {
		if (!isKV3Object(val)) continue;
		const nested = findStringArray(val, key);
		if (nested) return nested;
	}
	return null;
}

function collectOldPrefixIds(files: Iterable<string>): Set<bigint> {
	const ids = new Set<bigint>();
	for (const rawFile of files) {
		const normalized = stripCompiledSuffix(rawFile.toLowerCase());
		if (MOVED_PREFIXES.some(([oldPrefix]) => normalized.startsWith(oldPrefix))) {
			ids.add(resourceId(normalized));
		}
	}
	return ids;
}

function buildRemap(targetVpkFiles: Iterable<string>, sourceOldFiles: Iterable<string>): RemapData {
	const pathsByOldId = new Map<string, RemapEntry>();
	const dirs: Record<string, string> = {};
	const knownSet = new Set<bigint>();

	for (const rawFile of targetVpkFiles) {
		const file = rawFile.toLowerCase();
		const normalized = stripCompiledSuffix(file);

		if (MOVED_PREFIXES.some(([oldPrefix]) => normalized.startsWith(oldPrefix))) {
			knownSet.add(resourceId(normalized));
		}
		if (!file.endsWith('.vmdl_c')) continue;

		for (const [oldPrefix, newPrefix] of MOVED_PREFIXES) {
			if (!file.startsWith(newPrefix)) continue;

			const rest = normalized.slice(newPrefix.length);
			const slash = rest.lastIndexOf('/');
			const dir = slash === -1 ? '' : rest.slice(0, slash);
			const name = slash === -1 ? rest : rest.slice(slash + 1);
			const newId = resourceId(normalized).toString();
			const oldBase = dir ? `${oldPrefix}${dir}/` : oldPrefix;

			for (const prefix of name.startsWith('glove_') ? ['', 'v_', 'w_'] : ['']) {
				const oldPath = `${oldBase}${prefix}${name}`;
				const oldId = resourceId(oldPath).toString();
				pathsByOldId.set(oldId, { oldPath, newPath: normalized, oldId, newId });
			}

			const oldDir = dir ? `${oldPrefix}${dir}` : oldPrefix.slice(0, -1);
			const newDir = dir ? `${newPrefix}${dir}` : newPrefix.slice(0, -1);
			dirs[oldDir] = newDir;
		}
	}

	const reachable = collectOldPrefixIds(sourceOldFiles);
	const paths = [...pathsByOldId.values()].sort((a, b) => a.oldPath.localeCompare(b.oldPath));
	const knownIds = [...knownSet]
		.filter((id) => reachable.has(id))
		.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
		.map(String);

	return { paths, dirs: sortRecord(dirs), knownIds };
}

function findPhase2WeaponPairs(vpkFiles: Iterable<string>): string[] {
	const paths = new Set(Array.from(vpkFiles, (f) => stripCompiledSuffix(f.toLowerCase())));
	const prefix = 'phase2/weapons/models/';
	const suffix = '_ag2.vmdl';

	return [...paths]
		.filter((p) => p.startsWith(prefix) && p.endsWith(suffix))
		.map((p) => p.slice(prefix.length, -suffix.length))
		.filter((stem) => paths.has(`weapons/models/${stem}.vmdl`))
		.sort();
}

async function readSteamInf(infPath: string): Promise<VersionInfo> {
	const fields = new Map<string, string>();
	for (const line of (await Bun.file(infPath).text()).split(/\r?\n/)) {
		const eq = line.indexOf('=');
		if (eq > 0) fields.set(line.slice(0, eq).trim(), line.slice(eq + 1).trim());
	}

	const patchVersion = fields.get('PatchVersion');
	if (!patchVersion) throw new Error(`Missing PatchVersion in ${infPath}`);

	return {
		patchVersion,
		patchNumber: parsePatchNumber(patchVersion),
		clientVersion: fields.get('ClientVersion') ?? '',
		sourceRevision: fields.get('SourceRevision') ?? '',
		versionDate: fields.get('VersionDate') ?? '',
	};
}

async function loadInstall(root: string, name: string): Promise<Cs2Install> {
	const base = join(root, name);
	for (const dir of [join(base, 'game', 'csgo'), base]) {
		const infPath = join(dir, 'steam.inf');
		const vpkPath = join(dir, 'pak01_dir.vpk');
		const [hasInf, hasVpk] = await Promise.all([Bun.file(infPath).exists(), Bun.file(vpkPath).exists()]);
		if (hasInf && hasVpk) {
			return { name, vpkPath, version: await readSteamInf(infPath) };
		}
	}
	throw new Error(`Missing required CS2 install "${name}" under ${root} (expected steam.inf + pak01_dir.vpk)`);
}

function openVpk(cliPath: string, vpkPath: string): VpkReader {
	async function list(filters: string, opts?: { ext?: string; allowEmpty?: boolean }): Promise<string[]> {
		const args = ['-i', vpkPath, '-f', filters, ...(opts?.ext ? ['-e', opts.ext] : []), '--vpk_list'];
		const cmd = $`${cliPath} ${args}`;
		const text = await (opts?.allowEmpty ? cmd.nothrow() : cmd).text();
		return text
			.split(/\r?\n/)
			.map((line) => line.trim().split(/\s+/)[0] ?? '')
			.filter(Boolean);
	}

	async function* readData(filter: string, ext?: string): AsyncGenerator<{ path: string; data: KV3Object }> {
		let currentPath: string | null = null;
		let dataLines: string[] | null = null;

		const flush = () => {
			if (!currentPath || !dataLines) return null;
			const body = dataLines.join('\n').trim();
			return body ? { path: stripCompiledSuffix(currentPath), data: parseDataKv3(body) } : null;
		};

		const args = ['-i', vpkPath, '-f', filter, ...(ext ? ['-e', ext] : []), '-b', 'DATA'];
		for await (const line of $`${cliPath} ${args}`.lines()) {
			const match = ENTRY_HEADER_RE.exec(line);
			if (match?.[1]) {
				const entry = flush();
				if (entry) yield entry;
				currentPath = match[1];
				dataLines = null;
			} else if (line === DATA_MARKER) {
				dataLines = [];
			} else {
				dataLines?.push(line);
			}
		}

		const last = flush();
		if (last) yield last;
	}

	async function collect<T>(
		filter: string,
		ext: string,
		pick: (data: KV3Object) => T | null,
	): Promise<Record<string, T>> {
		const out: Record<string, T> = {};
		for await (const { path, data } of readData(filter, ext)) {
			const value = pick(data);
			if (value !== null) out[path] = value;
		}
		return sortRecord(out);
	}

	async function rerlRefs(filter: string, ext?: string): Promise<Set<string>> {
		const args = ['-i', vpkPath, '-f', filter, ...(ext ? ['-e', ext] : []), '-b', 'RERL'];
		const text = await $`${cliPath} ${args}`.text();
		return new Set([...text.matchAll(RERL_NAME_RE)].map((m) => m[1]!.toLowerCase()));
	}

	return { list, readData, collect, rerlRefs };
}

function extractMeshGroups(vpk: VpkReader, folder: string): Promise<Record<string, string[]>> {
	return vpk.collect(folder, 'vmdl_c', (data) => {
		const groups = findStringArray(data, 'm_meshGroups');
		return groups?.length && groups.every((g) => g.includes('_@')) ? groups : null;
	});
}

async function extractBoneMasks(vpk: VpkReader): Promise<string[]> {
	for await (const { data } of vpk.readData('animation/skeletons/characters/worldmodel.vnmskel_c')) {
		if (!Array.isArray(data.m_maskDefinitions)) continue;
		return data.m_maskDefinitions
			.filter(isKV3Object)
			.map((m) => m.m_ID)
			.filter((id): id is string => typeof id === 'string');
	}
	return [];
}

async function saveJson(outDir: string, filename: string, data: unknown, pretty = true): Promise<void> {
	const json = pretty ? `${JSON.stringify(data, null, 2)}\n` : `${JSON.stringify(data)}\n`;
	await Bun.write(join(outDir, filename), json);
}

async function extract14089Assets(
	cliPath: string,
	outDir: string,
	phase2: Cs2Install,
	pre14089: Cs2Install,
): Promise<void> {
	console.log(`\n=== 14089 era assets from ${phase2.version.patchVersion} (${phase2.name}) ===`);
	const vpk = openVpk(cliPath, phase2.vpkPath);

	console.log('[14089 1/3] Finding plain <-> phase2 weapon pairs...');
	const weaponVmdls = await vpk.list('weapons/models/,phase2/weapons/models/', { ext: 'vmdl_c' });
	const phase2Pairs = findPhase2WeaponPairs(weaponVmdls);
	await saveJson(outDir, '14089_phase2_weapons.json', phase2Pairs);
	console.log(`            ${phase2Pairs.length} weapon pairs -> 14089_phase2_weapons.json`);

	console.log('[14089 2/3] Extracting characters/models/ mesh groups...');
	const meshGroups = await extractMeshGroups(vpk, 'characters/models/');
	await saveJson(outDir, '14089_mesh_groups.json', meshGroups);
	console.log(`            ${Object.keys(meshGroups).length} models -> 14089_mesh_groups.json`);

	console.log('[14089 3/3] Deriving 14089 manifest additions (phase2 weapons, skeletons, RERL refs)...');
	const prev = openVpk(cliPath, pre14089.vpkPath);
	const [skeletons, prevFiles, phase2Rerl, prevRerl] = await Promise.all([
		vpk.list('animation/skeletons/weapons/', { ext: 'vnmskel_c' }),
		prev.list('phase2/weapons/models/,animation/skeletons/weapons/', { allowEmpty: true }),
		vpk.rerlRefs('phase2/weapons/models/', 'vmdl_c'),
		prev.rerlRefs('weapons/models/', 'vmdl_c'),
	]);
	const existing = new Set(prevFiles.map(stripCompiledSuffix));
	const addedRerl = [...phase2Rerl].filter((p) => MANIFEST_REF_EXT_RE.test(p) && !prevRerl.has(p));

	const manifest = [
		...new Set([
			...phase2Pairs.map((stem) => `phase2/weapons/models/${stem}_ag2.vmdl`),
			...skeletons.map(stripCompiledSuffix),
			...addedRerl,
		]),
	]
		.filter((p) => !existing.has(p))
		.sort();
	await saveJson(outDir, '14089_manifest.json', manifest);
	console.log(`            ${manifest.length} entries -> 14089_manifest.json`);
}

async function extractAg2Assets(
	cliPath: string,
	outDir: string,
	ag2: Cs2Install,
	preAg2Installs: Cs2Install[],
): Promise<void> {
	const tag = ag2.version.patchNumber;
	const vpk = openVpk(cliPath, ag2.vpkPath);
	console.log(`\n=== Target AG2 assets from ${ag2.version.patchVersion} (${ag2.name}) ===`);

	const reachableOldFiles = new Set<string>();
	for (const inst of preAg2Installs) {
		for (const file of await openVpk(cliPath, inst.vpkPath).list('characters/models/')) {
			reachableOldFiles.add(file);
		}
	}

	console.log(`[${tag} 1/6] Building model remap...`);
	const ag2ModelFiles = await vpk.list(MOVED_PREFIXES.flat().join(','));
	const remap = buildRemap(ag2ModelFiles, reachableOldFiles);
	await saveJson(outDir, `${tag}_remap.json`, remap);
	console.log(
		`            ${remap.paths.length} mappings, ${remap.knownIds.length} known old-prefix IDs -> ${tag}_remap.json`,
	);

	console.log(`[${tag} 2/6] Extracting AG2 worldmodel graphs...`);
	const graphs = await vpk.collect('animation/graphs/worldmodel/', 'vnmgraph_c', (data) => data);
	await saveJson(outDir, `${tag}_graphs.json`, graphs, false);
	console.log(`            ${Object.keys(graphs).length} graphs -> ${tag}_graphs.json`);

	console.log(`[${tag} 3/6] Extracting and stripping AG2 world clips...`);
	const clips = await vpk.collect('animation/anims/world/', 'vnmclip_c', stripClip);
	await saveJson(outDir, `${tag}_clips.json`, clips, false);
	console.log(`            ${Object.keys(clips).length} clips -> ${tag}_clips.json`);

	console.log(`[${tag} 4/6] Extracting agent model mesh groups...`);
	const agentMeshGroups = await extractMeshGroups(vpk, 'agents/models/');
	await saveJson(outDir, `${tag}_mesh_groups.json`, agentMeshGroups);
	console.log(`            ${Object.keys(agentMeshGroups).length} models -> ${tag}_mesh_groups.json`);

	console.log(`[${tag} 5/6] Extracting weapon skeletons...`);
	const weaponSkeletons = await vpk.collect('animation/skeletons/weapons/', 'vnmskel_c', (data) => {
		const bones = findStringArray(data, 'm_boneIDs');
		return bones?.length ? bones : null;
	});
	await saveJson(outDir, `${tag}_weapon_skeletons.json`, weaponSkeletons);
	console.log(`            ${Object.keys(weaponSkeletons).length} skeletons -> ${tag}_weapon_skeletons.json`);

	console.log(`[${tag} 6/6] Extracting worldmodel skeleton bone masks...`);
	const boneMasks = await extractBoneMasks(vpk);
	await saveJson(outDir, `${tag}_bone_masks.json`, boneMasks);
	console.log(`            ${boneMasks.length} bone masks -> ${tag}_bone_masks.json`);
}

async function main(): Promise<void> {
	const cliPath = requireEnv('SOURCE2VIEWER_CLI');
	const installsRoot = requireEnv('CS2_INSTALLS_ROOT');
	const outDir = resolve('./data');

	if (!(await Bun.file(cliPath).exists())) {
		throw new Error(`SOURCE2VIEWER_CLI not found: ${cliPath}`);
	}

	const [pre14089, phase2, preAg2, ag2] = await Promise.all([
		loadInstall(installsRoot, CS2_INSTALLS_FOLDERS.pre14089),
		loadInstall(installsRoot, CS2_INSTALLS_FOLDERS.phase2),
		loadInstall(installsRoot, CS2_INSTALLS_FOLDERS.preAg2),
		loadInstall(installsRoot, CS2_INSTALLS_FOLDERS.ag2),
	]);

	console.log(
		'Loaded installs:',
		[pre14089, phase2, preAg2, ag2].map((i) => `${i.name} (${i.version.patchVersion})`).join(', '),
	);

	await mkdir(outDir, { recursive: true });
	await saveJson(outDir, 'versions.json', {
		pre14089: pre14089.version,
		phase2: phase2.version,
		preAg2: preAg2.version,
		ag2: ag2.version,
	});

	await extract14089Assets(cliPath, outDir, phase2, pre14089);
	await extractAg2Assets(cliPath, outDir, ag2, [pre14089, phase2, preAg2]);

	console.log(`\nDone -> ${outDir}`);
}

await main();
