module Registry
  @count = 0
  @names = []

  def self.add(name)
    @names << name
    @last = name
    @count += 1
  end

  def self.count
    @count
  end

  def self.names
    @names
  end

  def self.last
    @last
  end

  def self.size
    count + names.length
  end
end

class Tally
  def initialize
    @count = Tally.zero
  end

  def count
    @count
  end

  def self.zero
    0
  end
end

p Registry.last
Registry.add("a")
Registry.add("bb")
puts Registry.count
p Registry.names
p Registry.last
puts Registry.size
puts Tally.new.count
