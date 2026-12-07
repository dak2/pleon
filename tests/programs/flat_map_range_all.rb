x = [[1.0, 2.0], [3.0, 4.0]].flat_map do |a, b|
  [(a * 10).to_i, (b * 10).to_i]
end
p x
e = [[1, 2]].select { |q| q.size > 5 }.flat_map { |q| q }
p e
p (0..3).all? { |i| i < 4 }
p (0..3).all? { |i| i < 3 }
p (0..3).any? { |i| i == 2 }
p (1..0).none? { |i| i == 2 }
p [[1, 2], [3]].flat_map { |q| q }
p [[1, 2], [3]].flat_map { |q| [q.size] }
p [[1, 2], [3]].map { |a, b| b }
