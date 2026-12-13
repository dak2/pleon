def label(i)
  "key#{i}"
end

h = {} #: Hash[String, Integer]
5000.times { |i| h[label(i)] = i }
puts h.size

sum = 0
5000.times { |i| sum += h.fetch(label(i)) }
puts sum

fresh = "key42,key9999,key4999,nokey".split(",")
fresh.each { |k| puts h.key?(k) }
puts h["key42"]
puts h["key9999"].nil?
puts h.fetch("key4999")

5000.times { |i| h[label(i).dup] = i * 2 }
puts h.size
puts h["key100"]

evens = 0
2500.times do |i|
  evens += h.delete(label(i * 2))
end
puts evens
puts h.size
puts h.key?("key2")
puts h.key?("key3")
puts h.delete("key2").nil?

5000.times { |i| h[label(i + 3000)] = i }
puts h.size
puts h["key7999"]
puts h["key3"]
ks = h.keys
puts ks[0]
puts ks[1]
puts ks[2]

pairs = {} #: Hash[[Integer, String], Integer]
2000.times { |i| pairs[[i, label(i)]] = i }
puts pairs.size
puts pairs[[1999, "key1999"]]
puts pairs[[1999, "key1998"]].nil?
puts pairs.delete([5, "key5"])
puts pairs.size

ints = {} #: Hash[Integer, Integer]
5000.times { |i| ints[i * 7919] = i }
2500.times { |i| ints.delete(i * 2 * 7919) }
puts ints.size
puts ints[7919]
puts ints[15838].nil?
