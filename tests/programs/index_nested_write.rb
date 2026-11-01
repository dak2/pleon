grid = [[1, 2], [3]]
grid[0][1] += 10
grid[1][0] *= 4
puts grid.fetch(0).fetch(1)
puts grid.fetch(1).fetch(0)
rows = { a: [1, 2] }
rows[:a][1] += 5
puts rows.fetch(:a).fetch(1)
grid[2][0] += 1
