empty = [{}]
mixed = { a: 1, "b" => 2 }
floats = { 1.5 => 1 }
pairs = { a: 1 }
pairs.each { |pair| puts pair }
pairs.merge(pairs)
pairs[:b] = "two"
