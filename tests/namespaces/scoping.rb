class Node
  def tag = "top"
end

module Tree
  class Node
    def tag = "tree"
  end

  class Leaf < Node
    def pair = [Node.new.tag, ::Node.new.tag]
  end
end

module Graph
  class Node
    def tag = "graph"
  end
end

module Outer
  module Mid
    module Deep
      DEPTH = 3

      class Probe
        def depth = DEPTH
      end
    end

    class Holder
      LIMIT = 10

      class Slot
        def limit = LIMIT
      end
    end
  end
end

module Greeter
  def greet = "hi"
end

module Zoo
  module Parts
    module Loud
      def shout = "HEY"
    end

    class Pebble
    end

    class Cat
      include Loud
      include Greeter

      def kind(x)
        case x
        when Pebble then "pebble"
        else "other"
        end
      end

      def pick(x) = identity(x)

      def identity(x) = x
    end

  end

  class RuntimeError < StandardError
  end

  def self.fail_here
    raise RuntimeError, "zoo"
    0
  end
end

puts Tree::Leaf.new.pair
puts Graph::Node.new.tag
puts Node.new.tag
puts Outer::Mid::Deep::Probe.new.depth
puts Outer::Mid::Holder::Slot.new.limit
cat = Zoo::Parts::Cat.new
puts cat.shout
puts cat.greet
puts cat.kind(Zoo::Parts::Pebble.new)
puts cat.kind(1)
puts cat.pick(7)
puts cat.pick("s")
begin
  Zoo.fail_here
rescue Zoo::RuntimeError => e
  puts "#{e.class}: #{e.message}"
end
begin
  raise "plain"
rescue RuntimeError => e
  puts "#{e.class}: #{e.message}"
end
