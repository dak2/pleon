class Inventory
  def initialize
    @counts = {}
  end

  def add(item, n)
    @counts[item] = @counts.fetch(item, 0) + n
  end

  def count(item)
    @counts.fetch(item, 0)
  end

  def report
    @counts.each do |item, n|
      puts "#{item}: #{n}"
    end
  end
end

def word_lengths(words)
  out = {} #: Hash[String, Integer]
  words.each { |w| out[w] = w.length }
  out
end

ages = { alice: 30, bob: 25 }
ages[:carol] = 41
puts ages[:alice]
puts ages[:dave].nil?
puts ages.size
puts ages.key?(:bob)
puts ages.fetch(:carol)
ages.each { |name, age| puts "#{name} is #{age}" }
puts ages.delete(:bob)
puts ages.delete(:bob).nil?
puts ages.keys
puts ages.values
ages.each_key { |k| puts k }
ages.each_value { |v| puts v + 1 }

squares = {} #: Hash[Integer, Integer]
i = 0
while i < 2000
  squares[i] = i * i
  i += 1
end
puts squares.size
puts squares[1999]
puts squares.fetch(77)
total = 0
squares.each_value { |v| total += v }
puts total

inv = Inventory.new
inv.add("apple", 3)
inv.add("pear", 2)
inv.add("apple" + "", 4)
puts inv.count("apple")
puts inv.count("plum")
inv.report

lengths = word_lengths(["a", "abc", "ab"])
puts lengths["abc"]
puts lengths.empty?
names = { 1 => "one", 2 => "two" }
puts names[2]
puts names.fetch(3, "many")
