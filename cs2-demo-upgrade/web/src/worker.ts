import init, {
	type DemoHeaderInfo,
	type DemoTrailerInfo,
	parseDemoHeader,
	parseDemoTrailer,
	upgradeDemo,
	type UpgradeProgress,
	type UpgradeResult,
} from '@/pkg/cs2_demo_upgrade_wasm';

export interface DemoInfo {
	header: DemoHeaderInfo;
	trailer: DemoTrailerInfo | null;
	fileSize: number;
}

const HEADER_CHUNK_BYTES = 65_536;

async function parseDemoInfo(file: File): Promise<DemoInfo> {
	const head = new Uint8Array(await file.slice(0, HEADER_CHUNK_BYTES).arrayBuffer());
	const header = parseDemoHeader(head);

	let trailer: DemoTrailerInfo | null = null;
	if (header.fileInfoOffset > 0 && header.fileInfoOffset < file.size) {
		try {
			const tail = new Uint8Array(await file.slice(header.fileInfoOffset).arrayBuffer());
			trailer = parseDemoTrailer(tail);
		} catch {
			trailer = null;
		}
	}

	return { header, trailer, fileSize: file.size };
}

const worker = self as unknown as {
	postMessage(message: unknown, transfer?: Transferable[]): void;
	onmessage: (e: MessageEvent<{ kind: 'inspect' | 'upgrade'; file: File }>) => void;
};

const wasmUrl = new URL('../pkg/cs2_demo_upgrade_wasm_bg.wasm', import.meta.url).href;
const ensureReady = () => init({ module_or_path: wasmUrl });

worker.onmessage = async (e) => {
	const { kind, file } = e.data;
	try {
		await ensureReady();
		if (kind === 'inspect') {
			worker.postMessage({ kind: 'info', data: await parseDemoInfo(file) });
		} else if (kind === 'upgrade') {
			const started = performance.now();
			const result = upgradeDemo(new Uint8Array(await file.arrayBuffer()), (p) => {
				worker.postMessage({ kind: 'progress', data: p });
			});
			worker.postMessage({ kind: 'done', result, time: (performance.now() - started) / 1000 }, [
				result.data.buffer,
			]);
		}
	} catch (err) {
		worker.postMessage({ kind: 'error', message: err instanceof Error ? err.message : String(err) });
	}
};

export type Message =
	| { kind: 'info'; data: DemoInfo }
	| { kind: 'progress'; data: UpgradeProgress }
	| { kind: 'done'; result: UpgradeResult; time: number }
	| { kind: 'error'; message: string };
