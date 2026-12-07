cache = {}
[1, 2].each { |n| cache[n.to_f] ||= n }
