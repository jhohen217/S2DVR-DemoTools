export const size = (n: number) =>
	n >= 1 << 30
		? (n / (1 << 30)).toFixed(2) + ' GB'
		: n >= 1 << 20
			? (n / (1 << 20)).toFixed(1) + ' MB'
			: (n / 1024).toFixed(0) + ' KB';
export const num = (n: number) => n.toLocaleString();
