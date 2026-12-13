groups = {}
groups[0] = [0]
[3, 4, 3].each do |k|
  (groups[k] ||= []) << k * 2
end
p groups
nested = {}
nested[0] = { 0 => 0 }
(nested[1] ||= {})[2] = 3
p nested
typed = {} #: Hash[String, Array[Integer]]
%w[a b a].each_with_index { |k, i| (typed[k] ||= []) << i }
p typed
