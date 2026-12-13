# sci_cell recurses on a path these inputs never take, so release builds
# keep it as a call instead of inlining it.
def sci_cell(cells, w, h, x, y)
  return sci_cell(cells, w, h, x - w, y) if x > 100

  cells[((y + h) % h) * w + (x + w) % w]
end

def sci_neighbors(cells, w, h, x, y)
  n = 0
  dy = -1
  while dy <= 1
    dx = -1
    while dx <= 1
      if dx != 0 || dy != 0
        n += sci_cell(cells, w, h, x + dx, y + dy)
      end
      dx += 1
    end
    dy += 1
  end
  n
end

def sci_step(cells, w, h)
  total = 0
  y = 1
  while y < h - 1
    x = 1
    while x < w - 1
      total += sci_neighbors(cells, w, h, x, y)
      x += 1
    end
    y += 1
  end
  total
end

cells = Array.new(25) { |i| i % 3 == 0 ? 1 : 0 }
acc = 0
k = 0
while k < 4
  acc += sci_step(cells, 5, 5)
  k += 1
end
puts acc
