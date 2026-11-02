f = ->(x) { 1 / x } #: ^(Integer) -> Integer
g = ->(x) { f.call(x) } #: ^(Integer) -> Integer
puts g.(1)
g.(0)
