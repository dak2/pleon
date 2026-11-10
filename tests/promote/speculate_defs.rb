def sd_next(cells, i)
  cells[i % 4] + 1
end

def sd_sum(cells, n)
  t = 0
  i = 0
  while i < n
    t = t + sd_next(cells, i) * 4611686018427387
    i += 1
  end
  t
end

cells = [4611686018427387900, 3, 5, 7]
puts sd_next(cells, 0)
puts sd_next(cells, 1)
puts sd_sum(cells, 1000)
