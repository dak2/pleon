counts = { "z" => 5 }
%w[a b a].each { |w| counts[w] ||= counts.size }
p counts
p(counts["z"] ||= 9)

buckets = [nil, [1]]
(buckets[0] ||= []) << 2
(buckets[1] ||= []) << 3
(buckets[4] ||= []) << 4
p buckets
flags = [nil, true]
p(flags[0] ||= false)
p(flags[1] ||= false)
p flags
