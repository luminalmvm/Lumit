// The class that stands a heading's first stem on the edge of its column, or
// nothing for a heading that opens on a letter already there (global.css).
export const opticalType = (title: string) => (/^[AJTVWXYZ]/i.test(title.trim()) ? undefined : "optical-type");
