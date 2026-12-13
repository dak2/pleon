def either_is_one(cells, i, j, first)
  x = first ? cells[i] : cells[j]
  x == 1
end

cells = [1, 0, 1]
puts either_is_one(cells, 0, 1, true)
puts either_is_one(cells, 0, 1, false)
puts either_is_one(cells, 5, 1, true)
puts either_is_one(cells, 0, 7, false)
