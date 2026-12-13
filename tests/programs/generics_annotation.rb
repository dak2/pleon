def ann_collect(x)
  out = [] #: Array[T]
  out << x
  out
end

puts ann_collect(1).size
puts ann_collect("a").fetch(0)
