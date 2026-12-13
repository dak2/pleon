xs = [1, 2, 3]
xs.each { puts _1 * 2 }
puts xs.map { _1 + 1 }
xs.each_with_index { puts _1 + _2 }
puts xs.select { _1.odd? }.size
