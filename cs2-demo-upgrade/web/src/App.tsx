import { useState } from 'react';

import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Progress, ProgressLabel, ProgressValue } from '@/components/ui/progress';
import type { UpgradeProgress } from '@/pkg/cs2_demo_upgrade_wasm';
import { type Result, useElapsed, useObjectUrl, useUpgrader } from '@/src/hooks';
import { num, size } from '@/src/utils';
import type { DemoInfo } from '@/src/worker';

type Row = [string, string | number];

function rows(file: File, d: DemoInfo | null): Row[] {
	if (!d) {
		return [
			['Size', size(file.size)],
			['Reading', '...'],
		];
	}
	return [
		['Map', d.header.map],
		['Server', d.header.server],
		['Patch', `${d.header.patchVersionFormatted}`],
		['Build', d.header.build],
		['Size', size(d.fileSize)],
		['Length', d.trailer !== null ? `${d.trailer.length} (${num(d.trailer.ticks)} ticks)` : '-'],
		['Frames', d.trailer !== null ? `${num(d.trailer.totalFrames)}` : '-'],
	];
}

function InfoSection({ rows }: { rows: Row[] }) {
	return (
		<div className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1.5">
			{rows.map(([k, v]) => [
				<p key={k + ':k'} className="text-muted-foreground">
					{k}
				</p>,
				<p key={k + ':v'}>{v}</p>,
			])}
		</div>
	);
}

function DropZone({ onFile, disabled }: { onFile: (file: File) => void; disabled: boolean }) {
	const [over, setOver] = useState(false);
	const take = (file: File | undefined) => {
		if (file && !disabled) onFile(file);
	};
	return (
		<Card className="bg-card rounded-lg p-4">
			<label
				className="w-full cursor-pointer rounded-lg border-ring border-2 border-dashed px-4 py-7 text-center data-disabled:cursor-wait data-disabled:opacity-60 data-over:border-primary"
				data-over={over || undefined}
				data-disabled={disabled || undefined}
				onDragOver={(e) => {
					e.preventDefault();
					setOver(!disabled);
				}}
				onDragLeave={() => setOver(false)}
				onDrop={(e) => {
					e.preventDefault();
					setOver(false);
					take(e.dataTransfer.files[0]);
				}}
			>
				<input
					type="file"
					accept=".dem"
					className="hidden"
					disabled={disabled}
					onChange={(e) => {
						take(e.target.files?.[0]);
						e.target.value = '';
					}}
				/>
				<strong>Choose a .dem file</strong> or drop it here
			</label>
		</Card>
	);
}

function InfoPanel({
	file,
	info,
	busy,
	onConvert,
}: {
	file: File;
	info: DemoInfo | null;
	busy: boolean;
	onConvert: () => void;
}) {
	return (
		<Card>
			<CardHeader>
				<CardTitle>{file.name}</CardTitle>
			</CardHeader>
			<CardContent className="gap-2 flex flex-col">
				<InfoSection rows={rows(file, info)} />
				{info !== null ? (
					<p className={info.header.supported ? 'text-green-700 dark:text-green-400' : 'text-destructive'}>
						{info.header.supported
							? `Can be converted from ${info.header.patchVersionFormatted} to 1.41.5.5`
							: `${info.header.patchVersionFormatted} is unsupported`}
					</p>
				) : null}
				<Button size={'lg'} disabled={!info?.header.supported || busy} onClick={onConvert}>
					Upgrade
				</Button>
			</CardContent>
		</Card>
	);
}

function ProgressPanel({ progress, busy }: { progress: UpgradeProgress | null; busy: boolean }) {
	const elapsed = useElapsed(busy);
	const pct = progress && progress.total > 0 ? Math.floor((100 * progress.done) / progress.total) : null;

	return (
		<Card>
			<CardContent className="flex flex-col gap-2 w-full">
				<Progress value={pct ?? 0} className="w-full">
					<ProgressLabel>{'Conversion progress'}</ProgressLabel>
					<ProgressValue />
				</Progress>
				<p className="my-0 text-sm text-muted-foreground">{elapsed.toFixed(0)} s</p>
			</CardContent>
		</Card>
	);
}

function ResultPanel({ fileName, result }: { fileName: string; result: Result }) {
	const url = useObjectUrl(result.data);
	const download = fileName.replace(/\.dem$/i, '') + '_upgraded.dem';

	return (
		<Card>
			<CardHeader>
				<CardTitle>Done</CardTitle>
			</CardHeader>
			<CardContent className="flex flex-col gap-4">
				<InfoSection
					rows={[
						['Version', `${result.patchFromFormatted} → ${result.patchToFormatted}`],
						['Size', `${size(result.bytesIn)} → ${size(result.bytesOut)}`],
						['Time', `${result.time.toFixed(1)} s`],
					]}
				/>
				<Button size={'lg'} nativeButton={false} render={<a href={url} download={download} />}>
					Save {download}
				</Button>
			</CardContent>
		</Card>
	);
}

function ErrorPanel({ message }: { message: string }) {
	return (
		<Card>
			<CardHeader>
				<CardTitle>Something went wrong</CardTitle>
			</CardHeader>
			<CardContent>
				<p className="my-0 whitespace-pre-wrap text-destructive">{message}</p>
			</CardContent>
		</Card>
	);
}

function App() {
	const u = useUpgrader();

	return (
		<div className="flex w-full min-h-dvh bg-muted">
			<main className="flex flex-col w-full max-w-170 p-4 mx-auto gap-4">
				<div className="flex justify-between items-end">
					<h1 className="text-2xl font-bold">CS2 Demo Upgrade</h1>
					<a
						href="https://github.com/ChetdeJong/cs2-demo-upgrade"
						target="_blank"
						rel="noreferrer"
						className="text-primary underline-offset-4 hover:underline underline decoration-sky-500/75 decoration-2 hover:decoration-sky-200"
					>
						See also desktop version here
					</a>
				</div>

				<p>
					Converts demos from 1.39.4.8 to 1.41.4.1 into currently compatible (1.41.5.5) version. <br />
					Everything runs locally in the browser: the demo is not uploaded.
				</p>

				<DropZone onFile={u.pick} disabled={u.loading || u.busy} />

				{u.file && (u.view === 'info' || u.view === 'progress') && (u.info != null || u.error == null) ? (
					<InfoPanel file={u.file} info={u.info} busy={u.busy} onConvert={u.convert} />
				) : null}

				{u.view === 'progress' ? <ProgressPanel key={u.run} progress={u.progress} busy={u.busy} /> : null}

				{u.file && u.view === 'done' && u.result ? (
					<ResultPanel fileName={u.file.name} result={u.result} />
				) : null}

				{u.error != null ? <ErrorPanel message={u.error} /> : null}
			</main>
		</div>
	);
}

export default App;
