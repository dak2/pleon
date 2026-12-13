require_relative "require/describable"

class Carton
  include Describable

  def initialize(items)
    @items = items
  end

  def label
    "box"
  end

  def size
    @items
  end
end

class Sack
  include Describable

  def label
    "bag"
  end
end

puts Carton.new(3).describe
puts Sack.new.describe

class Tote
  include Describable
end

puts Tote.new.describe
