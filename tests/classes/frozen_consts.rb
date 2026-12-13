class FrozenTable
  MODE = { hblank: 0, vblank: 1, drawing: 3 }.freeze
  DUTY = [[0.0, 1.0].freeze, [1.0, 0.0].freeze].freeze
  SIZES = [2, 8, 32].freeze
  LOGO = [[1, 2], [3]].map { |a| a.size }.freeze

  def initialize
    @mode = MODE[:drawing]
  end

  def run(i)
    p @mode, MODE[:vblank], MODE.size, MODE.key?(:hblank)
    p DUTY[i][1], DUTY.size
    p SIZES.include?(8), SIZES.sum, SIZES == [2, 8, 32]
    puts LOGO.inspect
    SIZES.each { |s| p s }
    copy = SIZES.dup
    copy << 64
    p copy
    puts SIZES.inspect
  end
end

FrozenTable.new.run(ARGV.size)
