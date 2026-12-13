def cell_at(cells, i)
  cells[i]
end

def ones(cells)
  n = 0
  i = 0
  while i < cells.size
    n += 1 if cells[i] == 1
    i += 1
  end
  n
end

cells = [1, 0, 1]
puts ones(cells)
puts cells[5] == 1
puts cells[-1] != 1
puts cell_at(cells, 2)
puts cell_at(cells, 3)
puts "after"
