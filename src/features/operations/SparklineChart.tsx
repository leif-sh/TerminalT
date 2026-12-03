interface SparklineChartProps {
  values: number[]
  max?: number
  color?: string
  label: string
  unit?: string
  height?: number
}

export function SparklineChart({
  values,
  max = 100,
  color = '#5f8cff',
  label,
  unit = '%',
  height = 38,
}: SparklineChartProps) {
  const width = 180
  const safeMax = max > 0 ? max : 1
  const points = values.length > 0 ? values : [0]
  const latest = points[points.length - 1] ?? 0
  const stepX = points.length > 1 ? width / (points.length - 1) : width

  const coords = points.map((value, index) => {
    const x = points.length > 1 ? index * stepX : width
    const clamped = Math.max(0, Math.min(safeMax, value))
    const y = height - 4 - (clamped / safeMax) * (height - 8)
    return { x, y }
  })

  const linePath = coords
    .map((pt, idx) => `${idx === 0 ? 'M' : 'L'} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`)
    .join(' ')
  const areaPath =
    coords.length > 1
      ? `${linePath} L ${coords[coords.length - 1].x.toFixed(1)} ${height} L ${coords[0].x.toFixed(1)} ${height} Z`
      : ''

  return (
    <div className="sparkline-card" aria-label={`${label}: ${latest.toFixed(1)}${unit}`}>
      <div className="sparkline-meta">
        <span>{label}</span>
        <strong>
          {unit === '%' ? `${latest.toFixed(1)}%` : `${latest.toFixed(1)}${unit}`}
        </strong>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
        <line x1="0" y1={height - 4} x2={width} y2={height - 4} stroke="rgba(95,140,255,0.14)" strokeWidth="1" />
        <line x1="0" y1={height / 2} x2={width} y2={height / 2} stroke="rgba(95,140,255,0.08)" strokeWidth="1" strokeDasharray="3 3" />
        {areaPath && <path d={areaPath} fill={color} fillOpacity="0.14" />}
        <path d={linePath} fill="none" stroke={color} strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </div>
  )
}
